//! Files attached to a message: read and checked when they are added, sent to
//! the agent as content blocks beside the prompt, and kept on disk for a
//! message that waits to start the agent's next turn.

use crate::model::{Attachment, AttachmentKind, AttachmentRef};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::Path;

/// Claude reads images up to 5 MB; the window shrinks bigger ones before sending.
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Images are read this big at most, so the window has something to shrink.
const MAX_IMAGE_FILE_BYTES: u64 = 40 * 1024 * 1024;
/// Base64 grows a PDF by a third; this keeps a message under the API's 32 MB.
const MAX_PDF_BYTES: u64 = 20 * 1024 * 1024;
const MAX_TEXT_BYTES: u64 = 512 * 1024;
const MAX_ATTACHMENTS: usize = 20;
const MAX_TOTAL_BYTES: usize = 28 * 1024 * 1024;

/// The image types Claude takes. Others are converted by the window first.
const SENDABLE_IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// Reads a file the user picked or dropped, or says why it cannot be sent. Images, PDFs and
/// text small enough go inline; anything else (a song, a video, a big log) goes by its path.
pub fn read(path: &Path) -> Result<Attachment, String> {
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    let meta = fs::metadata(path).map_err(|_| format!("{name} could not be opened."))?;
    if meta.is_dir() {
        return Err(format!("{name} is a folder. Mention it with @ instead."));
    }
    let size = meta.len();
    let mut head = Vec::with_capacity(8192);
    fs::File::open(path)
        .and_then(|file| file.take(8192).read_to_end(&mut head))
        .map_err(|_| format!("{name} could not be read."))?;
    let inline = if image_type(&head).is_some() {
        size <= MAX_IMAGE_FILE_BYTES
    } else if head.starts_with(b"%PDF") {
        size <= MAX_PDF_BYTES
    } else {
        !head.contains(&0) && size <= MAX_TEXT_BYTES
    };
    if inline {
        let bytes = fs::read(path).map_err(|_| format!("{name} could not be read."))?;
        if let Ok(attachment) = from_bytes(&name, &bytes) {
            return Ok(attachment);
        }
    }
    let whole = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Ok(on_disk(&name, &whole, size))
}

/// A file the agent is to open from disk: its path, and what it is in a few words.
fn on_disk(name: &str, path: &Path, size: u64) -> Attachment {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (media_type, what) = match ext.as_str() {
        "mp3" => ("audio/mpeg", "Audio"),
        "m4a" => ("audio/mp4", "Audio"),
        "aac" => ("audio/aac", "Audio"),
        "wav" => ("audio/wav", "Audio"),
        "aif" | "aiff" => ("audio/aiff", "Audio"),
        "flac" => ("audio/flac", "Audio"),
        "ogg" | "oga" | "opus" => ("audio/ogg", "Audio"),
        "caf" => ("audio/x-caf", "Audio"),
        "mid" | "midi" => ("audio/midi", "Audio"),
        "mov" => ("video/quicktime", "Video"),
        "mp4" => ("video/mp4", "Video"),
        "m4v" => ("video/x-m4v", "Video"),
        "webm" => ("video/webm", "Video"),
        "mkv" => ("video/x-matroska", "Video"),
        "avi" => ("video/x-msvideo", "Video"),
        "pdf" => ("application/pdf", "PDF"),
        "png" => ("image/png", "Image"),
        "jpg" | "jpeg" => ("image/jpeg", "Image"),
        "gif" => ("image/gif", "Image"),
        "webp" => ("image/webp", "Image"),
        "heic" | "heif" => ("image/heic", "Image"),
        "tif" | "tiff" => ("image/tiff", "Image"),
        "psd" => ("image/vnd.adobe.photoshop", "Image"),
        "txt" | "log" | "md" | "csv" | "tsv" | "json" | "jsonl" | "xml" | "srt" | "vtt" => ("text/plain", "Text"),
        "doc" | "docx" => ("application/msword", "Word"),
        "xls" | "xlsx" => ("application/vnd.ms-excel", "Excel"),
        "ppt" | "pptx" => ("application/vnd.ms-powerpoint", "PowerPoint"),
        "pages" | "numbers" | "key" => ("application/octet-stream", "iWork"),
        "zip" => ("application/zip", "Archive"),
        "gz" | "tgz" | "tar" | "7z" | "rar" | "xz" | "bz2" => ("application/octet-stream", "Archive"),
        "glb" => ("model/gltf-binary", "3D model"),
        "gltf" => ("model/gltf+json", "3D model"),
        "obj" | "fbx" | "stl" | "usdz" | "blend" => ("application/octet-stream", "3D model"),
        "ttf" | "otf" | "woff" | "woff2" => ("application/octet-stream", "Font"),
        _ => ("application/octet-stream", "File"),
    };
    Attachment {
        kind: AttachmentKind::File,
        name: name.to_string(),
        media_type: media_type.into(),
        data: path.to_string_lossy().into_owned(),
        detail: format!("{what} · {}", megabytes(size)),
        thumb: None,
    }
}

/// Keeps a pasted file that cannot go inline in Ruddy's folder, so it can go by its path.
pub fn keep(dir: &Path, name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    let name = Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Pasted file".into());
    let folder = dir.join("files").join(crate::model::new_id());
    let path = folder.join(&name);
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, bytes))
        .map_err(|err| format!("{name} could not be kept to send: {err}"))?;
    read(&path)
}

/// An attachment as words for an agent that takes text: a text inside its tags, or where a
/// file sent by its path is.
pub fn as_text(file: &Attachment) -> String {
    let name = file.name.replace('"', "'");
    match file.kind {
        AttachmentKind::File => format!(
            "<attachment name=\"{name}\" type=\"{}\">\nA file on this computer ({}), not sent inline. Open it from its path:\n{}\n</attachment>",
            file.media_type, file.detail, file.data
        ),
        _ => format!("<attachment name=\"{name}\">\n{}\n</attachment>", file.data),
    }
}

/// Works out what kind of file this is from its first bytes, not its name.
pub fn from_bytes(name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    let size = bytes.len() as u64;
    if let Some(media_type) = image_type(bytes) {
        return Ok(Attachment {
            kind: AttachmentKind::Image,
            name: name.to_string(),
            media_type: media_type.to_string(),
            data: base64(bytes),
            detail: String::new(),
            thumb: None,
        });
    }
    if bytes.starts_with(b"%PDF") {
        if size > MAX_PDF_BYTES {
            return Err(format!("{name} is too big to attach ({}). PDFs can be up to 20 MB.", megabytes(size)));
        }
        let pages = pdf_pages(bytes);
        return Ok(Attachment {
            kind: AttachmentKind::Pdf,
            name: name.to_string(),
            media_type: "application/pdf".into(),
            data: base64(bytes),
            detail: match pages {
                0 => megabytes(size),
                1 => format!("1 page · {}", megabytes(size)),
                n => format!("{n} pages · {}", megabytes(size)),
            },
            thumb: None,
        });
    }
    let head = &bytes[..bytes.len().min(8192)];
    if !head.contains(&0) {
        if let Ok(text) = std::str::from_utf8(bytes) {
            if size > MAX_TEXT_BYTES {
                return Err(format!(
                    "{name} is too long to attach ({}). If it is in the project, mention it with @ instead.",
                    megabytes(size)
                ));
            }
            return Ok(Attachment {
                kind: AttachmentKind::Text,
                name: name.to_string(),
                media_type: "text/plain".into(),
                data: text.to_string(),
                detail: lines(text),
                thumb: None,
            });
        }
    }
    Err(format!("{name} is not an image, a PDF or text, and has no path to send it by."))
}

fn image_type(bytes: &[u8]) -> Option<&'static str> {
    let brand = bytes.get(8..12);
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'I', b'I', 0x2a, 0, ..] | [b'M', b'M', 0, 0x2a, ..] => Some("image/tiff"),
        [b'B', b'M', ..] if bytes.len() > 26 => Some("image/bmp"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..]
            if matches!(brand, Some(b"heic" | b"heix" | b"hevc" | b"heif" | b"mif1" | b"msf1")) =>
        {
            Some("image/heic")
        }
        _ => None,
    }
}

/// Counts page objects. Good enough for a label; 0 when the file hides them.
fn pdf_pages(bytes: &[u8]) -> usize {
    let mut count = 0;
    let mut rest = bytes;
    while let Some(at) = find(rest, b"/Type") {
        rest = &rest[at + 5..];
        let skip = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let after = &rest[skip..];
        if after.starts_with(b"/Page") && !after.get(5).is_some_and(|b| b.is_ascii_alphanumeric()) {
            count += 1;
        }
    }
    count
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn lines(text: &str) -> String {
    match text.lines().count() {
        1 => "1 line".into(),
        n => format!("{n} lines"),
    }
}

fn megabytes(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", (bytes / 1024).max(1))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from(chunk[0]) << 16
            | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(ABC[(n >> 18) as usize & 63] as char);
        out.push(ABC[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ABC[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ABC[n as usize & 63] as char } else { '=' });
    }
    out
}

fn is_base64(data: &str) -> bool {
    data.len() % 4 == 0 && data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

/// Checks what the window sends before anything is saved or started.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(format!("A message can carry {MAX_ATTACHMENTS} attachments at most."));
    }
    let mut total = 0;
    for a in attachments {
        total += a.data.len();
        match a.kind {
            AttachmentKind::Image => {
                if !SENDABLE_IMAGES.contains(&a.media_type.as_str()) || !is_base64(&a.data) {
                    return Err(format!("{} is not an image Ruddy can send.", a.name));
                }
                if a.data.len() / 4 * 3 > MAX_IMAGE_BYTES {
                    return Err(format!("{} is still over 5 MB. Try a smaller image.", a.name));
                }
            }
            AttachmentKind::Pdf => {
                if a.media_type != "application/pdf" || !is_base64(&a.data) {
                    return Err(format!("{} is not a PDF Ruddy can send.", a.name));
                }
            }
            AttachmentKind::Text => {
                if a.data.len() as u64 > MAX_TEXT_BYTES {
                    return Err(format!("{} is too long to attach.", a.name));
                }
            }
            AttachmentKind::File => {
                let path = Path::new(&a.data);
                if !path.is_absolute() {
                    return Err(format!("{} has no path to send it by.", a.name));
                }
                if !path.exists() {
                    return Err(format!("{} is no longer at {}. Attach it again.", a.name, a.data));
                }
            }
        }
    }
    if total > MAX_TOTAL_BYTES {
        return Err("Together the attachments are too big for one message. Send some of them in the next one.".into());
    }
    Ok(())
}

/// The message content the agent receives: the files first, then what the user wrote.
pub fn content(prompt: &str, attachments: &[Attachment]) -> Value {
    if attachments.is_empty() {
        return Value::String(prompt.to_string());
    }
    let mut blocks: Vec<Value> = attachments
        .iter()
        .map(|a| match a.kind {
            AttachmentKind::Image => json!({
                "type": "image",
                "source": { "type": "base64", "media_type": a.media_type, "data": a.data },
            }),
            AttachmentKind::Pdf => json!({
                "type": "document",
                "title": a.name,
                "source": { "type": "base64", "media_type": "application/pdf", "data": a.data },
            }),
            AttachmentKind::Text | AttachmentKind::File => json!({ "type": "text", "text": as_text(a) }),
        })
        .collect();
    if !prompt.is_empty() {
        blocks.push(json!({ "type": "text", "text": prompt }));
    }
    Value::Array(blocks)
}

pub fn refs(attachments: &[Attachment]) -> Vec<AttachmentRef> {
    attachments
        .iter()
        .map(|a| AttachmentRef {
            kind: a.kind,
            name: a.name.clone(),
            detail: a.detail.clone(),
            thumb: a.thumb.clone(),
            preview: (a.kind == AttachmentKind::Text).then(|| preview(&a.data)),
        })
        .collect()
}

/// How many lines of a text its card keeps, and how much of each.
const PREVIEW_LINES: usize = 4;
const PREVIEW_CHARS: usize = 120;

/// The start of a text, as its card shows it: the first few lines, each cut short.
pub fn preview(text: &str) -> String {
    text.lines()
        .take(PREVIEW_LINES)
        .map(|line| line.chars().take(PREVIEW_CHARS).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether the window made this attachment from a long paste ("Pasted text",
/// "Pasted text 2"), rather than from a file.
pub fn is_paste(attachment: &Attachment) -> bool {
    attachment.kind == AttachmentKind::Text
        && attachment.name.strip_prefix("Pasted text").is_some_and(|rest| {
            rest.is_empty() || (rest.starts_with(' ') && rest.trim_start().parse::<u32>().is_ok())
        })
}

/// The words a paste would be named by: its first line with words in it, without
/// the Markdown marks in front (#, >, -, *, +), and never a code fence.
pub fn first_words(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("```") && !line.starts_with("~~~"))
        .map(|line| line.trim_start_matches(|c: char| matches!(c, '#' | '>' | '-' | '*' | '+') || c.is_whitespace()))
        .find(|line| !line.is_empty())
}

/// Keeps a message's attachments, for when it waits to start the agent's next turn.
pub fn save(dir: &Path, message_id: &str, attachments: &[Attachment]) {
    if attachments.is_empty() {
        return;
    }
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        fs::write(dir.join(format!("{message_id}.json")), serde_json::to_vec(attachments)?)
    };
    if let Err(err) = write() {
        eprintln!("ruddy: could not keep the attachments of {message_id}: {err}");
    }
}

pub fn load(dir: &Path, message_id: &str) -> Option<Vec<Attachment>> {
    let text = fs::read(dir.join(format!("{message_id}.json"))).ok()?;
    serde_json::from_slice(&text).ok()
}

/// Lets go of what a message carried, once the message itself is gone from its thread.
pub fn forget(dir: &Path, message_id: &str) {
    let _ = fs::remove_file(dir.join(format!("{message_id}.json")));
}

/// Why there is no screenshot, for the box to show. `code` is `screen-denied` when macOS keeps the
/// screen from Ruddy, which the user can change in System Settings, and `failed` for the rest.
#[derive(Debug, PartialEq, Serialize)]
pub struct NoScreenshot {
    code: &'static str,
    message: String,
}

impl NoScreenshot {
    fn failed(message: impl Into<String>) -> Self {
        Self { code: "failed", message: message.into() }
    }

    /// macOS keeps the permission with the signature it was given to, so a Ruddy signed another way
    /// is refused though its switch is on, until it is taken off the list and added again.
    #[cfg(target_os = "macos")]
    fn denied() -> Self {
        Self {
            code: "screen-denied",
            message: "Ruddy can’t take screenshots. Turn it on under Screen & System Audio Recording, then try again. \
                      Already on? Remove it with −, add it back and restart Ruddy. Screenshots record no sound."
                .into(),
        }
    }
}

/// macOS's word on the screen. It is asked about Ruddy, and holds for the `screencapture` Ruddy starts.
#[cfg(target_os = "macos")]
mod screen {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }

    /// Looks without asking the user. macOS looks it up each time, so a yes given since counts.
    pub fn allowed() -> bool {
        // SAFETY: takes nothing and returns a C bool.
        unsafe { CGPreflightScreenCaptureAccess() }
    }

    /// Has macOS ask the user, if it still will. False, unless Ruddy was allowed by now: the box
    /// then says what to do, and the next screenshot looks again.
    pub fn ask() -> bool {
        // SAFETY: as above.
        unsafe { CGRequestScreenCaptureAccess() }
    }
}

/// A file that is gone once this is, however its use ended.
#[cfg(target_os = "macos")]
struct Passing(std::path::PathBuf);

#[cfg(target_os = "macos")]
impl Drop for Passing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Lets the user drag over an area or pick a window, and returns the picture, which is also left
/// on the clipboard. `None` if they pressed Escape.
#[cfg(target_os = "macos")]
pub fn screenshot() -> Result<Option<Attachment>, NoScreenshot> {
    // First, or the user would pick an area only to be refused.
    if !screen::allowed() && !screen::ask() {
        return Err(NoScreenshot::denied());
    }
    let file = Passing(std::env::temp_dir().join(format!("ruddy-screenshot-{}.png", crate::model::new_id())));
    let run = crate::sys::command("/usr/sbin/screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(&file.0)
        .output()
        .map_err(|err| NoScreenshot::failed(format!("Could not take a screenshot: {err}")))?;
    let Some(png) = taken(&file.0, &run, screen::allowed)? else { return Ok(None) };
    let picture = from_bytes("screenshot.png", &png).map_err(NoScreenshot::failed)?;
    // On the clipboard too, as the Mac's own ⌃⇧⌘4 leaves it, to paste into other apps.
    crate::sys::copy_png(&file.0);
    Ok(Some(picture))
}

/// What `screencapture` came to: the picture, `None` if the user called it off, or why there is none.
#[cfg(target_os = "macos")]
fn taken(file: &Path, run: &std::process::Output, allowed: impl Fn() -> bool) -> Result<Option<Vec<u8>>, NoScreenshot> {
    if let Some(png) = fs::read(file).ok().filter(|bytes| image_type(bytes).is_some()) {
        return Ok(Some(png));
    }
    // Its words are the same whatever kept the picture from it, so macOS is asked again: the
    // permission can go while the user picks an area.
    if !allowed() {
        return Err(NoScreenshot::denied());
    }
    match complaint(&run.stderr) {
        Some(why) if !why.to_ascii_lowercase().contains("cancel") => {
            Err(NoScreenshot::failed(format!("Could not take a screenshot. macOS said: {why}")))
        }
        None if file.exists() => Err(NoScreenshot::failed("Could not take a screenshot: its file holds no picture.")),
        None if !matches!(run.status.code(), Some(0 | 1)) => {
            Err(NoScreenshot::failed(format!("Could not take a screenshot: it stopped early ({}).", run.status)))
        }
        _ => Ok(None),
    }
}

/// What `screencapture` said went wrong, without its name in front. Lines a framework logs
/// (`… screencapture[812:9a] …`) are not about the picture.
#[cfg(target_os = "macos")]
fn complaint(stderr: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(|line| line.trim().trim_start_matches("screencapture: "))
        .find(|line| !line.is_empty() && !line.contains("screencapture["))
        .map(str::to_string)
}

/// On Windows: Windows' own snipping overlay (`ms-screenclip:`, as Win+Shift+S opens it). It
/// puts the picture on the clipboard, where Ruddy takes it. `None` once the overlay has gone with
/// nothing new on the clipboard (Escape), or after a while with no picture.
#[cfg(windows)]
pub fn screenshot() -> Result<Option<Attachment>, NoScreenshot> {
    use std::time::{Duration, Instant};
    const OVERLAY: &str = "ScreenClippingHost.exe";
    let before = crate::sys::clipboard_count();
    crate::sys::open_url("ms-screenclip:").map_err(|err| NoScreenshot::failed(format!("Could not open the snipping tool: {err}")))?;
    let started = Instant::now();
    let mut seen_overlay = false;
    let mut quiet_since: Option<Instant> = None;
    while started.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(150));
        if crate::sys::clipboard_count() != before {
            if let Some(png) = crate::sys::paste_picture() {
                return from_bytes("screenshot.png", &png).map(Some).map_err(NoScreenshot::failed);
            }
        }
        // The overlay's own process, where Windows has one: once it has gone with nothing taken,
        // the user pressed Escape. A picture can follow it by a moment.
        if crate::strays::running(OVERLAY) {
            seen_overlay = true;
            quiet_since = None;
        } else if seen_overlay {
            let since = *quiet_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(1500) {
                return Ok(None);
            }
        }
    }
    Ok(None)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn screenshot() -> Result<Option<Attachment>, NoScreenshot> {
    Err(NoScreenshot::failed("Screenshots only work on macOS and Windows for now."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, data: &str) -> Attachment {
        Attachment {
            kind: AttachmentKind::Text,
            name: name.into(),
            media_type: "text/plain".into(),
            data: data.into(),
            detail: String::new(),
            thumb: None,
        }
    }

    #[test]
    fn a_texts_card_keeps_its_first_lines() {
        let long = "x".repeat(300);
        let kept = refs(&[text("Pasted text", &format!("one\r\n\n{long}\nfour\nfive"))]);
        assert_eq!(kept[0].preview.as_deref(), Some(format!("one\n\n{}\nfour", "x".repeat(120)).as_str()));
        let picture = Attachment { kind: AttachmentKind::Image, media_type: "image/png".into(), data: "AAAA".into(), ..text("a.png", "") };
        assert_eq!(refs(&[picture])[0].preview, None);
        // A message saved before cards kept lines still loads.
        let old: AttachmentRef = serde_json::from_str(r#"{"kind":"text","name":"Pasted text","detail":"59 lines","thumb":null}"#).unwrap();
        assert_eq!(old.preview, None);
    }

    #[test]
    fn pastes_are_told_from_files() {
        assert!(is_paste(&text("Pasted text", "")));
        assert!(is_paste(&text("Pasted text 3", "")));
        assert!(!is_paste(&text("Pasted text.md", "")));
        assert!(!is_paste(&text("Pasted text notes", "")));
        assert!(!is_paste(&text("notes.txt", "")));
    }

    #[test]
    fn a_paste_is_named_by_its_first_words() {
        assert_eq!(first_words("\n\n# Settings export and import\n\nAdd a way"), Some("Settings export and import"));
        assert_eq!(first_words("```rust\nfn main() {}\n```"), Some("fn main() {}"));
        assert_eq!(first_words("> - quoted item"), Some("quoted item"));
        assert_eq!(first_words("---\n\n   \n"), None);
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert!(is_base64(&base64(b"any bytes at all")));
    }

    #[test]
    fn files_are_told_apart_by_their_first_bytes() {
        let png = from_bytes("shot.dat", b"\x89PNG\r\n\x1a\nrest").unwrap();
        assert_eq!((png.kind, png.media_type.as_str()), (AttachmentKind::Image, "image/png"));
        let heic = from_bytes("IMG_1.HEIC", b"\0\0\0\x18ftypheic\0\0\0\0").unwrap();
        assert_eq!(heic.media_type, "image/heic");
        let text = from_bytes("error.log", b"one\ntwo\nthree\n").unwrap();
        assert_eq!((text.kind, text.detail.as_str(), text.data.as_str()), (AttachmentKind::Text, "3 lines", "one\ntwo\nthree\n"));
        assert!(from_bytes("demo.mov", b"\0\0\0\x14ftypqt  \0\0\0\0\xff\xfe").is_err());
    }

    #[test]
    fn songs_videos_and_big_files_go_by_their_path() {
        let dir = std::env::temp_dir().join(format!("ruddy-attach-{}", crate::model::new_id()));
        fs::create_dir_all(&dir).unwrap();
        let song = dir.join("Arcadia Terr 3.m4a");
        fs::write(&song, b"\0\0\0\x20ftypM4A \0\0\0\0\xff\xfe").unwrap();
        let read = read(&song).unwrap();
        assert_eq!((read.kind, read.media_type.as_str()), (AttachmentKind::File, "audio/mp4"));
        assert!(Path::new(&read.data).is_absolute() && read.data.ends_with("Arcadia Terr 3.m4a"), "{}", read.data);
        assert!(read.detail.starts_with("Audio · "), "{}", read.detail);
        let said = as_text(&read);
        assert!(said.contains("type=\"audio/mp4\"") && said.contains(&read.data), "{said}");
        assert!(check(std::slice::from_ref(&read)).is_ok());

        // Text too long to send inline goes by its path as well.
        let log = dir.join("build.log");
        fs::write(&log, "x\n".repeat(300_000)).unwrap();
        assert_eq!(super::read(&log).unwrap().kind, AttachmentKind::File);

        // A pasted song is kept in Ruddy's folder, and goes by that path.
        let kept = keep(&dir.join("kept"), "../Loop.mp3", b"ID3\x04\0\0\0\0\0\0\xff\xfb").unwrap();
        assert_eq!((kept.kind, kept.name.as_str(), kept.media_type.as_str()), (AttachmentKind::File, "Loop.mp3", "audio/mpeg"));
        assert!(kept.data.starts_with(&*dir.join("kept").join("files").to_string_lossy()) || kept.data.contains("/kept/files/"), "{}", kept.data);

        fs::remove_dir_all(&dir).unwrap();
        // Moved since it was attached: said before anything starts.
        assert!(check(&[read]).unwrap_err().contains("no longer at"));
    }

    /// `screencapture` having ended with `code`, saying `stderr`.
    #[cfg(target_os = "macos")]
    fn ended(code: i32, stderr: &str) -> std::process::Output {
        use std::os::unix::process::ExitStatusExt;
        std::process::Output { status: std::process::ExitStatus::from_raw(code << 8), stdout: Vec::new(), stderr: stderr.into() }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_screenshot_not_taken_says_why_only_when_something_went_wrong() {
        let none = std::env::temp_dir().join(format!("ruddy-no-shot-{}.png", crate::model::new_id()));
        let (yes, no) = (|| true, || false);
        // Called off: nothing to say, whichever way it ends.
        assert_eq!(taken(&none, &ended(0, ""), yes), Ok(None));
        assert_eq!(taken(&none, &ended(1, "\n"), yes), Ok(None));
        assert_eq!(taken(&none, &ended(1, "No selection to capture. Cancelling\n"), yes), Ok(None));
        let logged = "2026-12-22 16:34:19.087 screencapture[24214:f17c95] CoreText note\n";
        assert_eq!(taken(&none, &ended(1, logged), yes), Ok(None));
        // macOS keeps the screen from Ruddy: the same words as any other failure, so macOS says which.
        let refused = "could not create image from rect\n";
        assert_eq!(taken(&none, &ended(1, refused), no), Err(NoScreenshot::denied()));
        let failed = taken(&none, &ended(1, refused), yes).unwrap_err();
        assert_eq!((failed.code, failed.message.as_str()), ("failed", "Could not take a screenshot. macOS said: could not create image from rect"));
        let twice = taken(&none, &ended(1, &format!("{logged}screencapture: cannot run two interactive screen captures at a time\n")), yes).unwrap_err();
        assert!(twice.code == "failed" && twice.message.ends_with("said: cannot run two interactive screen captures at a time"), "{twice:?}");
        // Killed, or an exit it does not make by itself.
        let killed = std::process::Output { status: std::os::unix::process::ExitStatusExt::from_raw(9), ..ended(0, "") };
        assert_eq!(taken(&none, &killed, yes).unwrap_err().code, "failed");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_screenshots_file_is_read_and_then_gone() {
        let path = std::env::temp_dir().join(format!("ruddy-shot-{}.png", crate::model::new_id()));
        {
            let file = Passing(path.clone());
            // Cut short, it is no picture, and not the user's doing.
            fs::write(&file.0, b"").unwrap();
            assert_eq!(taken(&file.0, &ended(0, ""), || true).unwrap_err().code, "failed");
            fs::write(&file.0, b"\x89PNG\r\n\x1a\nrest").unwrap();
            // A picture is a picture, whatever was logged beside it.
            assert_eq!(taken(&file.0, &ended(0, "some warning"), || true), Ok(Some(b"\x89PNG\r\n\x1a\nrest".to_vec())));
        }
        assert!(!path.exists());
        // Never made: nothing to take away.
        drop(Passing(path));
    }

    /// The box shows the button to System Settings for `screen-denied` alone.
    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_refused_screen_sends_the_user_to_system_settings() {
        let denied = serde_json::to_value(NoScreenshot::denied()).unwrap();
        assert_eq!(denied["code"], "screen-denied");
        assert!(denied["message"].as_str().unwrap().contains("under Screen & System Audio Recording, then try again. Already on? Remove it"));
        assert_eq!(serde_json::to_value(NoScreenshot::failed("No.")).unwrap(), json!({ "code": "failed", "message": "No." }));
        // Linked, and answers without asking the user.
        let _ = screen::allowed();
    }

    #[test]
    fn pdf_pages_are_counted_but_not_the_page_tree() {
        let pdf = b"%PDF-1.4\n<< /Type /Pages /Count 2 >>\n<< /Type /Page >>\n<</Type/Page/Parent 2 0 R>>";
        let read = from_bytes("report.pdf", pdf).unwrap();
        assert_eq!(read.kind, AttachmentKind::Pdf);
        assert!(read.detail.starts_with("2 pages"), "{}", read.detail);
    }

    #[test]
    fn attachments_go_first_and_the_prompt_last() {
        let image = Attachment {
            kind: AttachmentKind::Image,
            name: "a.png".into(),
            media_type: "image/png".into(),
            data: "AAAA".into(),
            detail: String::new(),
            thumb: None,
        };
        let paste = Attachment {
            kind: AttachmentKind::Text,
            name: "Pasted text".into(),
            media_type: "text/plain".into(),
            data: "line".into(),
            detail: "1 line".into(),
            thumb: None,
        };
        assert_eq!(content("hi", &[]), json!("hi"));
        let blocks = content("Why?", &[image.clone(), paste]);
        assert_eq!(blocks[0]["type"], "image");
        assert_eq!(blocks[0]["source"]["data"], "AAAA");
        assert_eq!(blocks[1]["text"], "<attachment name=\"Pasted text\">\nline\n</attachment>");
        assert_eq!(blocks[2], json!({ "type": "text", "text": "Why?" }));
        // Nothing written: only the files go.
        assert_eq!(content("", &[image]).as_array().unwrap().len(), 1);
    }

    #[test]
    fn unsendable_attachments_are_refused() {
        let heic = Attachment {
            kind: AttachmentKind::Image,
            name: "IMG_1.HEIC".into(),
            media_type: "image/heic".into(),
            data: "AAAA".into(),
            detail: String::new(),
            thumb: None,
        };
        assert!(check(&[heic.clone()]).is_err());
        let png = Attachment { media_type: "image/png".into(), ..heic };
        assert!(check(&[png.clone()]).is_ok());
        let broken = Attachment { data: "not base64!".into(), ..png };
        assert!(check(&[broken]).is_err());
    }
}
