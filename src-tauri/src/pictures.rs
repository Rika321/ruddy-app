//! Pictures a step returned: a screenshot a tool took, or an image file the
//! agent read. Claude Code hands them back inside the step's result, already
//! shrunk for the model. Codex passes on what another server's tool returned
//! as that server gave it (`returned`). Each is kept as a file in the app data
//! folder, and the step carries a small reference to it, so a thread stays
//! light however many pictures it has. The window loads them through the
//! `ruddypic` scheme.
//! A step may also leave its picture as a file and only name it in its result,
//! as a browser does for a screenshot the agent gave a file name (`keep_files`).
//! Checked against Claude Code 2.1.326 and Codex 0.171.0.

use crate::model::{Item, Picture};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::http::{header, Response, StatusCode};

/// The window asks for a kept picture as `ruddypic://localhost/<thread>~<file>`.
pub const SCHEME: &str = "ruddypic";
/// A step keeps this many pictures at most.
const MAX_PER_STEP: usize = 12;
/// Claude Code shrinks pictures to a few hundred kilobytes. Far beyond that, it is not one.
const MAX_BYTES: usize = 24 * 1024 * 1024;

/// What a `user` event says about one step: whether it failed, the pictures
/// it returned, still as base64, and what it said in words.
pub struct StepResult<'a> {
    pub step: &'a str,
    pub failed: bool,
    pub images: Vec<&'a str>,
    /// The result's text. A step may name a picture it saved without returning it.
    pub texts: Vec<&'a str>,
}

/// The step results in a `user` event. Tool results come back as user messages.
pub fn results(event: &Value) -> Vec<StepResult<'_>> {
    event["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "tool_result")
        .filter_map(|block| {
            let step = block["tool_use_id"].as_str()?;
            // A result is plain text, or a list of blocks that may hold pictures.
            let parts = || block["content"].as_array().into_iter().flatten();
            let images = parts()
                .filter(|part| part["type"] == "image" && part["source"]["type"] == "base64")
                .filter_map(|part| part["source"]["data"].as_str())
                .take(MAX_PER_STEP)
                .collect();
            let texts = match block["content"].as_str() {
                Some(text) => vec![text],
                None => parts().filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect(),
            };
            Some(StepResult {
                step,
                failed: block["is_error"].as_bool().unwrap_or(false),
                images,
                texts,
            })
        })
        .collect()
}

/// The pictures, still as base64, and the words in what a tool of another server
/// returned, in that server's own form: `{"type":"image","data":…}` beside
/// `{"type":"text","text":…}`. Codex hands a step's result on this way.
pub fn returned(content: &Value) -> (Vec<&str>, Vec<&str>) {
    let parts = || content.as_array().into_iter().flatten();
    let images = parts().filter(|part| part["type"] == "image").filter_map(|part| part["data"].as_str()).take(MAX_PER_STEP).collect();
    let texts = parts().filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect();
    (images, texts)
}

/// Keeps a step's pictures in the thread's folder and returns what the step
/// should carry. One that is not a picture, or cannot be written, is left out.
pub fn keep(dir: &Path, thread_id: &str, step_id: &str, images: &[&str]) -> Vec<Picture> {
    let pictures = images.iter().map(|data| if data.len() / 4 * 3 > MAX_BYTES { None } else { decode(data) });
    store(dir, thread_id, step_id, pictures)
}

/// Keeps pictures a step left as files instead of returning them, the same way.
/// The files stay where they are. One that is too large or cannot be read is left out.
pub fn keep_files(dir: &Path, thread_id: &str, step_id: &str, files: &[PathBuf]) -> Vec<Picture> {
    let pictures = files.iter().take(MAX_PER_STEP).map(|file| {
        let fits = fs::metadata(file).is_ok_and(|about| about.is_file() && about.len() <= MAX_BYTES as u64);
        if fits {
            fs::read(file).ok()
        } else {
            None
        }
    });
    store(dir, thread_id, step_id, pictures)
}

/// Writes each picture into the thread's folder, named for its step and its place among the step's pictures.
fn store(dir: &Path, thread_id: &str, step_id: &str, pictures: impl Iterator<Item = Option<Vec<u8>>>) -> Vec<Picture> {
    if !is_name(thread_id) {
        return Vec::new();
    }
    let folder = dir.join(thread_id);
    let mut stem: String = step_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(80)
        .collect();
    if stem.is_empty() {
        stem.push_str("step");
    }
    let mut kept = Vec::new();
    for (n, bytes) in pictures.enumerate() {
        let Some(bytes) = bytes else { continue };
        let Some((media_type, ending)) = kind(&bytes) else { continue };
        let file = format!("{stem}-{n}.{ending}");
        let written = fs::create_dir_all(&folder).and_then(|_| fs::write(folder.join(&file), &bytes));
        if let Err(err) = written {
            eprintln!("ruddy: could not keep a picture from {step_id}: {err}");
            continue;
        }
        let (width, height) = size(&bytes).unwrap_or((0, 0));
        kept.push(Picture {
            file,
            media_type: media_type.into(),
            width,
            height,
            bytes: bytes.len() as u64,
        });
    }
    kept
}

/// Gives a fork copies of the pictures on the steps it takes along, so that they
/// do not go when the thread they came from does.
pub fn carry(dir: &Path, from: &str, to: &str, items: &[Item]) {
    let files: Vec<&str> = items
        .iter()
        .flat_map(|item| match item {
            Item::Tool { pictures, .. } => pictures.iter().map(|picture| picture.file.as_str()).collect(),
            _ => Vec::new(),
        })
        .filter(|file| is_name(file))
        .collect();
    if files.is_empty() || !is_name(from) || !is_name(to) {
        return;
    }
    let (source, target) = (dir.join(from), dir.join(to));
    if let Err(err) = fs::create_dir_all(&target) {
        eprintln!("ruddy: could not keep the pictures of {to}: {err}");
        return;
    }
    for file in files {
        let _ = fs::copy(source.join(file), target.join(file));
    }
}

/// Removes everything kept for a thread that is gone.
pub fn forget(dir: &Path, thread_id: &str) {
    if is_name(thread_id) {
        let _ = fs::remove_dir_all(dir.join(thread_id));
    }
}

/// Answers the window's request for a kept picture. `path` is the path of the
/// address it asked for: `/<thread>~<file>`.
pub fn respond(dir: &Path, path: &str) -> Response<Vec<u8>> {
    let asked = path.trim_start_matches('/').replacen("%7E", "~", 1).replacen("%7e", "~", 1);
    let found = asked
        .split_once('~')
        .filter(|(thread, file)| is_name(thread) && is_name(file))
        .and_then(|(thread, file)| fs::read(dir.join(thread).join(file)).ok())
        .and_then(|bytes| Some((kind(&bytes)?.0, bytes)));
    let response = match found {
        Some((media_type, bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, media_type)
            // A kept picture never changes, and the window reads it again to copy it.
            .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    };
    response.unwrap_or_default()
}

/// A name that is safe as one part of a path: a thread's id, or a kept file.
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Standard base64, as the agent sends pictures. `None` for anything else.
pub fn decode(data: &str) -> Option<Vec<u8>> {
    let text = data.trim_end_matches('=');
    if data.len() % 4 != 0 || data.len() - text.len() > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let mut held: u32 = 0;
    let mut bits = 0;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// What kind of picture this is, by its first bytes: its media type and its file ending.
fn kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(("image/png", "png")),
        [0xff, 0xd8, 0xff, ..] => Some(("image/jpeg", "jpg")),
        [b'G', b'I', b'F', b'8', ..] => Some(("image/gif", "gif")),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(("image/webp", "webp")),
        _ => None,
    }
}

/// Width and height in pixels, read from the picture's header.
fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| Some(u32::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])));
    let le16 = |at: usize| Some(u32::from(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])));
    let le24 = |at: usize| Some(le16(at)? | u32::from(*bytes.get(at + 2)?) << 16);
    let be32 = |at: usize| Some(be16(at)? << 16 | be16(at + 2)?);
    match kind(bytes)?.1 {
        "png" => Some((be32(16)?, be32(20)?)),
        "gif" => Some((le16(6)?, le16(8)?)),
        "jpg" => {
            // Segments follow one another. The frame header has the size.
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                match marker {
                    // Padding before a marker.
                    0xff => at += 1,
                    // Markers with nothing after them.
                    0x01 | 0xd0..=0xd8 => at += 2,
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => return Some((be16(at + 7)?, be16(at + 5)?)),
                    // The picture's data starts, or the file ends, with no frame header seen.
                    0xd9 | 0xda => return None,
                    _ => at += 2 + be16(at + 2)? as usize,
                }
            }
        }
        "webp" => match bytes.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            b"VP8L" => {
                let packed = le16(21)? | le16(23)? << 16;
                Some(((packed & 0x3fff) + 1, (packed >> 14 & 0x3fff) + 1))
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::base64;
    use crate::model::new_id;
    use serde_json::json;

    /// A 64×64 red square.
    const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAeUlEQVR4nO3PQQkAMAzAwEqqfyWTMxF7HINABFzm7H7dcEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFj11DCoEeQfDvOQAAAABJRU5ErkJggg==";

    /// The start of a JPEG that is 1280 wide and 800 high, with a segment before its frame header.
    fn jpeg() -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, b'J', b'F'];
        bytes.extend([0xff, 0xdb, 0x00, 0x03, 0x00]);
        bytes.extend([0xff, 0xc2, 0x00, 0x11, 0x08, 0x03, 0x20, 0x05, 0x00, 0x03]);
        bytes
    }

    fn temp() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ruddy-pictures-{}", new_id()))
    }

    #[test]
    fn base64_reads_back_what_was_written() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0xfb, 0xff, 0xbf, 0x00, 0x10]] {
            assert_eq!(decode(&base64(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!(decode("Zm9v"), Some(b"foo".to_vec()));
        assert_eq!(decode("Zm9"), None, "not a whole group");
        assert_eq!(decode("Zm9v===="), None, "too much padding");
        assert_eq!(decode("Zm 9"), None, "not base64");
    }

    #[test]
    fn sizes_are_read_from_the_header() {
        let png = decode(RED_PNG).unwrap();
        assert_eq!(kind(&png), Some(("image/png", "png")));
        assert_eq!(size(&png), Some((64, 64)));
        assert_eq!(kind(&jpeg()), Some(("image/jpeg", "jpg")));
        assert_eq!(size(&jpeg()), Some((1280, 800)));
        assert_eq!(size(b"GIF89a\x40\x01\xc8\x00\x80"), Some((320, 200)));
        // 640 wide and 400 high, each stored as one less.
        assert_eq!(size(b"RIFF\x1e\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x7f\x02\0\x8f\x01\0"), Some((640, 400)));
        assert_eq!(size(b"RIFF\x1e\0\0\0WEBPVP8 \x10\0\0\0\0\0\0\x9d\x01\x2a\x80\x02\x90\x01"), Some((640, 400)));
        // A header that stops short has no size, and text is not a picture.
        assert_eq!(size(&jpeg()[..14]), None);
        assert_eq!(kind(b"<svg xmlns"), None);
    }

    #[test]
    fn a_step_result_gives_up_its_pictures() {
        // As Claude Code sends them: a screenshot tool's result, a failed step, plain text, and a tool list.
        let event = json!({
            "type": "user",
            "message": { "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "toolu_01shot", "content": [
                    { "type": "text", "text": "Captured the page." },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": RED_PNG } },
                    { "type": "image", "source": { "type": "url", "url": "https://example.com/a.png" } },
                ] },
                { "type": "tool_result", "tool_use_id": "toolu_02bash", "is_error": true, "content": "exit 1" },
                { "type": "tool_result", "tool_use_id": "toolu_03find", "content": [{ "type": "tool_reference", "tool_name": "x" }] },
                { "type": "text", "text": "[Image: original 3000x3000, displayed at 2000x2000]" },
            ] },
            "tool_use_result": [{ "type": "image", "source": { "type": "base64", "data": RED_PNG } }],
        });
        let found = results(&event);
        let seen: Vec<(&str, bool, usize)> = found.iter().map(|r| (r.step, r.failed, r.images.len())).collect();
        assert_eq!(seen, [("toolu_01shot", false, 1), ("toolu_02bash", true, 0), ("toolu_03find", false, 0)]);
        assert_eq!(found[0].images[0], RED_PNG);
        // What each result said in words comes along, for a step that names a picture it saved.
        assert_eq!(found[0].texts, ["Captured the page."]);
        assert_eq!(found[1].texts, ["exit 1"]);
        assert!(found[2].texts.is_empty());
        // A message the user typed is not a step result.
        assert!(results(&json!({ "message": { "content": "hello" } })).is_empty());
    }

    #[test]
    fn what_another_servers_tool_returned_gives_up_its_pictures() {
        // As Codex passes on a browser's screenshot: a link to the file it saved, and the picture.
        let content = json!([
            { "type": "text", "text": "### Result\n- [Screenshot of viewport](/data/browser/out/t/page-1.png)" },
            { "type": "image", "data": RED_PNG, "mimeType": "image/png" },
            { "type": "resource", "resource": { "uri": "file:///a.txt", "text": "not a picture" } },
            { "type": "image", "mimeType": "image/png" },
        ]);
        let (images, texts) = returned(&content);
        assert_eq!(images, [RED_PNG]);
        assert_eq!(texts, ["### Result\n- [Screenshot of viewport](/data/browser/out/t/page-1.png)"]);
        // A step that was refused, or returned nothing, has neither.
        assert_eq!(returned(&json!([])), (Vec::new(), Vec::new()));
        assert_eq!(returned(&Value::Null), (Vec::new(), Vec::new()));
        let many = json!(vec![json!({ "type": "image", "data": RED_PNG }); 40]);
        assert_eq!(returned(&many).0.len(), MAX_PER_STEP);
    }

    #[test]
    fn pictures_are_kept_and_served_by_name() {
        let dir = temp();
        let kept = keep(&dir, "thread-1", "toolu_01/../shot", &[RED_PNG, "not a picture", "aGVsbG8="]);
        // The file is named by what it is, not by what the step claimed, and only the picture is kept.
        assert_eq!(kept.len(), 1, "{kept:?}");
        let picture = &kept[0];
        assert_eq!(picture.file, "toolu_01shot-0.png");
        assert_eq!((picture.media_type.as_str(), picture.width, picture.height), ("image/png", 64, 64));
        assert_eq!(picture.bytes, decode(RED_PNG).unwrap().len() as u64);

        let served = respond(&dir, "/thread-1~toolu_01shot-0.png");
        assert_eq!(served.status(), StatusCode::OK);
        assert_eq!(served.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(served.body(), &decode(RED_PNG).unwrap());
        assert_eq!(respond(&dir, "/thread-1%7Etoolu_01shot-0.png").status(), StatusCode::OK);

        // Nothing outside a thread's own folder is ever read.
        std::fs::write(dir.join("state.png"), decode(RED_PNG).unwrap()).unwrap();
        for path in ["/thread-1~../state.png", "/..~state.png", "/thread-1~missing.png", "/thread-1", "/~", ""] {
            assert_eq!(respond(&dir, path).status(), StatusCode::NOT_FOUND, "{path}");
        }
        assert!(keep(&dir, "../elsewhere", "toolu_01", &[RED_PNG]).is_empty());

        forget(&dir, "thread-1");
        assert_eq!(respond(&dir, "/thread-1~toolu_01shot-0.png").status(), StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pictures_left_as_files_are_kept_too() {
        let dir = temp();
        let saved = dir.join("saved");
        std::fs::create_dir_all(&saved).unwrap();
        let (shot, notes, missing) = (saved.join("home page.png"), saved.join("notes.png"), saved.join("missing.png"));
        std::fs::write(&shot, decode(RED_PNG).unwrap()).unwrap();
        std::fs::write(&notes, "not a picture, whatever it is called").unwrap();

        // Only the picture is kept: not the text, the file that is not there, or the folder.
        let kept = keep_files(&dir, "thread-1", "toolu_02shot", &[shot.clone(), notes, missing, saved.clone()]);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].file, "toolu_02shot-0.png");
        assert_eq!((kept[0].media_type.as_str(), kept[0].width, kept[0].height), ("image/png", 64, 64));
        // The copy is the thread's own, so it stays when the saved file goes.
        std::fs::remove_file(&shot).unwrap();
        assert_eq!(respond(&dir, "/thread-1~toolu_02shot-0.png").body(), &decode(RED_PNG).unwrap());
        assert!(keep_files(&dir, "../elsewhere", "toolu_02shot", &[saved.join("notes.png")]).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
