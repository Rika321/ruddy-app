//! What a command printed, kept as a file per step in a folder per thread, apart from the store.
//! A turn's commands can print far more than the store should hold, or than the window should
//! be sent with each change. The step carries a `Ran`; the card under it asks for the rest.

use crate::model::{now_ms, Item, Ran};
use crate::pictures::is_name;
use std::fs;
use std::path::{Path, PathBuf};

/// How much of what one command printed is kept. Past it, only the end is.
pub const MAX_BYTES: usize = 1024 * 1024;
/// How much of a command its step keeps.
pub const COMMAND_MAX: usize = 16 * 1024;

/// How a command ended, as its agent told it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Printed {
    pub output: String,
    pub code: Option<i32>,
    /// How long it ran. None: from when its step began until now.
    pub ms: Option<u64>,
    pub stopped: bool,
}

/// A command as its step keeps it: without the blank lines around it, and not past `COMMAND_MAX`.
pub fn command(command: &str) -> String {
    let command = command.trim_matches(|c: char| c == '\n' || c == '\r');
    let mut end = command.len().min(COMMAND_MAX);
    while !command.is_char_boundary(end) {
        end -= 1;
    }
    command[..end].trim_end().to_string()
}

/// What a terminal would have made of the text: its colours and other escapes taken out, and
/// a line written over (a progress bar) as it was left.
pub fn clean(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            // A control sequence: numbers and marks, then one letter.
            Some('[') => {
                while let Some(&next) = chars.peek() {
                    chars.next();
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            // A command to the terminal (a title, a link), to the bell or ESC \.
            Some(']') => {
                while let Some(next) = chars.next() {
                    if next == '\u{7}' || (next == '\u{1b}' && chars.peek() == Some(&'\\')) {
                        if next == '\u{1b}' {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let plain = plain.replace("\r\n", "\n");
    if !plain.contains('\r') {
        return plain;
    }
    plain
        .split('\n')
        .map(|line| line.rsplit('\r').find(|part| !part.is_empty()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The end of what was printed, if it is longer than `MAX_BYTES`: from the first whole line.
fn end_of(text: &str) -> (&str, bool) {
    if text.len() <= MAX_BYTES {
        return (text, false);
    }
    let mut start = text.len() - MAX_BYTES;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let rest = &text[start..];
    let line = rest.find('\n').filter(|at| *at < 4096).map_or(0, |at| at + 1);
    (&rest[line..], true)
}

fn file(dir: &Path, thread_id: &str, step_id: &str) -> Option<PathBuf> {
    let stem: String = step_id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(80).collect();
    (is_name(thread_id) && !stem.is_empty()).then(|| dir.join(thread_id).join(format!("{stem}.txt")))
}

/// Keeps what a step printed in the thread's folder, cleaned. Returns how many bytes were
/// kept, and whether only the end was. Nothing printed writes nothing.
pub fn keep(dir: &Path, thread_id: &str, step_id: &str, output: &str) -> (u64, bool) {
    let cleaned = clean(output);
    let (kept, cut) = end_of(cleaned.trim_end_matches('\n'));
    if kept.trim().is_empty() {
        return (0, false);
    }
    let Some(path) = file(dir, thread_id, step_id) else { return (0, false) };
    let written = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&path, kept));
    match written {
        Ok(()) => (kept.len() as u64, cut),
        Err(err) => {
            eprintln!("ruddy: could not keep what {step_id} printed: {err}");
            (0, false)
        }
    }
}

/// Puts how a command ended on its step, once what it printed is kept.
pub fn ended(items: &mut [Item], step: &str, printed: &Printed, (bytes, cut): (u64, bool)) {
    for item in items {
        if let Item::Tool { id, at, run: Some(run), .. } = item {
            if id == step {
                run.code = printed.code;
                run.ms = printed.ms.or_else(|| Some(now_ms().saturating_sub(*at)));
                run.stopped = printed.stopped;
                run.bytes = bytes;
                run.cut = cut;
            }
        }
    }
}

/// What a step printed, as kept.
pub fn read(dir: &Path, thread_id: &str, step_id: &str) -> Option<String> {
    let bytes = fs::read(file(dir, thread_id, step_id)?).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Gives a fork copies of what the commands it takes along printed, and of its steps' kept
/// details (`details.rs`), so that they do not go when the thread they came from does.
pub fn carry(dir: &Path, from: &str, to: &str, items: &[Item]) {
    crate::details::carry(dir, from, to, items);
    for item in items {
        if let Item::Tool { id, run: Some(Ran { bytes: 1.., .. }), .. } = item {
            if let (Some(source), Some(target)) = (file(dir, from, id), file(dir, to, id)) {
                let copied = target.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::copy(source, &target));
                if let Err(err) = copied {
                    eprintln!("ruddy: could not keep what {id} printed for {to}: {err}");
                }
            }
        }
    }
}

/// Removes everything kept for a thread that is gone.
pub fn forget(dir: &Path, thread_id: &str) {
    if is_name(thread_id) {
        let _ = fs::remove_dir_all(dir.join(thread_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ToolState;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-outputs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn command_step(id: &str) -> Item {
        Item::Tool {
            id: id.into(),
            at: now_ms() - 1500,
            name: "Bash".into(),
            summary: "Ran cargo test".into(),
            state: ToolState::Running,
            pictures: Vec::new(),
            sent_files: None,
            page: None,
            app: None,
            run: Some(Ran::new("cargo test")),
            marks: None,
        }
    }

    #[test]
    fn a_terminal_s_colours_and_progress_bars_are_taken_out() {
        assert_eq!(clean("\u{1b}[1m\u{1b}[32m   Compiling\u{1b}[0m ruddy v0.1.4"), "   Compiling ruddy v0.1.4");
        assert_eq!(clean("\u{1b}]8;;https://x.dev\u{7}link\u{1b}]8;;\u{1b}\\ done"), "link done");
        assert_eq!(clean("a\r\nb\r\n"), "a\nb\n");
        assert_eq!(clean("Downloading 10%\rDownloading 100%\nok"), "Downloading 100%\nok");
        assert_eq!(clean("plain words ✓\n"), "plain words ✓\n");
    }

    #[test]
    fn what_a_command_printed_is_kept_read_carried_and_forgotten() {
        let dir = folder("keep");
        assert_eq!(keep(&dir, "t1", "toolu_01", "test result: ok\n\n"), (15, false));
        assert_eq!(read(&dir, "t1", "toolu_01").as_deref(), Some("test result: ok"));
        // Nothing printed, nothing written.
        assert_eq!(keep(&dir, "t1", "toolu_02", " \n"), (0, false));
        assert!(read(&dir, "t1", "toolu_02").is_none());
        // Names that are not names keep nothing.
        assert_eq!(keep(&dir, "../t1", "toolu_03", "x"), (0, false));
        assert_eq!(keep(&dir, "t1", "///", "x"), (0, false));

        let mut step = command_step("toolu_01");
        if let Item::Tool { run: Some(run), .. } = &mut step {
            run.bytes = 15;
        }
        carry(&dir, "t1", "t2", &[step, command_step("toolu_02")]);
        assert_eq!(read(&dir, "t2", "toolu_01").as_deref(), Some("test result: ok"));
        assert!(!dir.join("t2").join("toolu_02.txt").exists());

        forget(&dir, "t1");
        assert!(read(&dir, "t1", "toolu_01").is_none() && read(&dir, "t2", "toolu_01").is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn past_a_mebibyte_only_the_end_is_kept_from_a_whole_line() {
        let dir = folder("long");
        let line = "test window::tests::keeps_open ... ok ✓\n";
        let long = line.repeat(MAX_BYTES / line.len() + 50) + "test result: ok";
        let (bytes, cut) = keep(&dir, "t1", "c1", &long);
        assert!(cut && bytes as usize <= MAX_BYTES && bytes as usize > MAX_BYTES - line.len(), "{bytes}");
        let kept = read(&dir, "t1", "c1").unwrap();
        assert!(kept.starts_with("test window::") && kept.ends_with("test result: ok"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_step_says_how_its_command_ended() {
        let mut items = vec![command_step("c1")];
        let printed = Printed { output: "boom".into(), code: Some(101), ms: None, stopped: false };
        ended(&mut items, "c1", &printed, (4, false));
        let Item::Tool { run: Some(run), .. } = &items[0] else { panic!("a command") };
        assert_eq!((run.code, run.bytes, run.cut, run.stopped), (Some(101), 4, false, false));
        assert!(run.ms.is_some_and(|ms| (1500..60_000).contains(&ms)), "{:?}", run.ms);
        assert_eq!(command("\n  cargo test -p router  \n\n"), "  cargo test -p router");
        assert_eq!(command(&"é".repeat(COMMAND_MAX)).len(), COMMAND_MAX);
    }
}
