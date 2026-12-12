//! The harness's own record of a session, read from its file, and copied for a fork.
//!
//! DeepSeek Harness can fork a session, but only its own app can ask it to: the interface
//! Ruddy talks to (ACP) has no call for it. What its fork writes is simple, though, and a
//! session made that way is carried on over ACP like any other. So Ruddy writes the same
//! thing itself: the parent's events up to a turn's end, then the mark that says "what
//! comes before this was inherited", under a header with a new id.
//!
//! A session is one folder, `<home>/sessions/<project folder>/<id>/`, holding
//! `session.v4.jsonl.zstd`: zstd frames one after another. The first holds one line, the
//! header; each later one holds a batch of event lines, numbered from 0 by `seq`. A turn is
//! everything from `turn/start` to `turn/end`.
//!
//! This is the harness's private format, version 4 (seen with harness 0.2.2-rc.5). Anything
//! else is refused, with a reason the thread can show: a copy the harness cannot read would
//! also break its list of that project's sessions.
//!
//! The record also says what the harness says nowhere else while a turn runs over ACP: that
//! it compacted the conversation (`compaction/summary`, then `compaction/end`, always inside
//! a turn when the harness does it by itself), and what it measures by to decide when (the
//! window in `request/context`, what a reply may write in `request/header`).

use crate::model::{new_id, now_ms};
use serde::Deserialize;
use serde_json::{json, Map, Number, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The version of the format this code knows, and the file a session of that version is kept in.
const FORMAT: u64 = 4;
const FILE: &str = "session.v4.jsonl.zstd";
/// About how much text goes into one frame of a copy.
const FRAME: usize = 1 << 20;

const NO_RECORD: &str = "DeepSeek Harness has no record of this conversation to copy.";
const OTHER_FORM: &str = "This DeepSeek Harness keeps conversations in a form Ruddy cannot copy yet, so this thread can’t be forked.";
const NOTHING_FINISHED: &str = "DeepSeek Harness has no finished turn of this conversation to copy yet.";
const NOT_A_TURN_END: &str = "Ruddy’s note of where this turn ended does not match DeepSeek Harness’s record, so it cannot fork from here. Fork the whole thread instead.";

/// One frame of the file: where its bytes are, and which lines it holds (line 0 is the header).
struct Frame {
    start: usize,
    end: usize,
    first: usize,
    lines: usize,
}

/// What a fork, and the end of a turn, need to know of one event.
struct Event {
    turn_start: bool,
    turn_end: bool,
    time: Number,
    /// What it says of compacting or of what the harness measures by, if it is one of those.
    note: Option<Note>,
}

/// An event that says something about how full the conversation is.
#[derive(Debug, PartialEq)]
enum Note {
    /// A compaction summed up part of the conversation: about this many tokens, if it said.
    Summed { id: String, tokens: Option<u64> },
    /// A compaction is over. One that failed says why.
    Ended { id: String, failed: bool },
    /// What a reply may write, as the requests were set up from here on.
    Reserve(Option<u64>),
    /// The model's window, from here on.
    Window(Option<u64>),
}

/// The kinds of event a `Note` is read from. The others are not read past their first fields.
const NOTED: [&str; 4] = ["compaction/summary", "compaction/end", "request/header", "request/context"];

/// The `Note` in an event line of one of the `NOTED` kinds.
fn note_of(kind: &str, line: &str) -> Option<Note> {
    let event: Value = serde_json::from_str(line).ok()?;
    let data = &event["data"];
    let id = || data["compactionId"].as_str().map(str::to_string);
    match kind {
        "compaction/summary" => Some(Note::Summed { id: id()?, tokens: data["shadowedTokenCount"].as_u64() }),
        "compaction/end" => Some(Note::Ended { id: id()?, failed: data.get("error").is_some_and(|error| !error.is_null()) }),
        "request/header" => Some(Note::Reserve(data["header"]["config"]["maxTokens"].as_u64())),
        "request/context" => Some(Note::Window(data["contextWindow"].as_u64())),
        _ => None,
    }
}

/// The first fields of an event line. The rest of the line is not looked at.
#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: String,
    seq: u64,
    time: Number,
}

/// A session's record as it stands on disk. The harness may be adding to it meanwhile:
/// it only ever appends whole frames, and a frame that is not all there yet is left out.
pub(super) struct Record {
    /// The session's folder.
    dir: PathBuf,
    bytes: Vec<u8>,
    frames: Vec<Frame>,
    header: Map<String, Value>,
    /// The events, by `seq`.
    events: Vec<Event>,
}

/// A copy that was made.
#[derive(Debug)]
pub(super) struct Forked {
    /// The harness's id of the new session.
    pub id: String,
    /// Its folder, for taking it away again if the harness will not open it.
    pub dir: PathBuf,
}

/// The session's folder. The harness names it after the id, under a folder it names after
/// the project's path; that naming is its own, so the folder is looked for, not worked out.
pub(super) fn folder(home: &Path, session: &str) -> Option<PathBuf> {
    // Only an id that is its own folder name: the harness writes other characters differently.
    let plain = !session.is_empty()
        && session != "."
        && session != ".."
        && session.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !plain {
        return None;
    }
    let projects = std::fs::read_dir(home.join("sessions")).ok()?;
    projects.flatten().map(|project| project.path().join(session)).find(|dir| dir.is_dir())
}

fn frame_text(bytes: &[u8]) -> Option<String> {
    String::from_utf8(zstd::stream::decode_all(bytes).ok()?).ok()
}

/// One frame holding `text`, with a checksum, as the harness writes its own.
fn frame_of(text: &str) -> Result<Vec<u8>, String> {
    let packed = (|| {
        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), zstd::DEFAULT_COMPRESSION_LEVEL)?;
        encoder.include_checksum(true)?;
        encoder.write_all(text.as_bytes())?;
        encoder.finish()
    })();
    packed.map_err(|err: std::io::Error| format!("Could not write the copy of the conversation: {err}"))
}

impl Record {
    /// Reads the record of `session` from the harness's home.
    pub(super) fn read(home: &Path, session: &str) -> Result<Self, String> {
        let dir = folder(home, session).ok_or(NO_RECORD)?;
        let path = dir.join(FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                // A record under another name is one of another version of the format.
                let other = std::fs::read_dir(&dir).ok().into_iter().flatten().flatten().any(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    name.starts_with("session.") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zstd"))
                });
                return Err(if other { OTHER_FORM } else { NO_RECORD }.into());
            }
        };

        let mut frames = Vec::new();
        let mut header: Option<Map<String, Value>> = None;
        let mut events = Vec::new();
        let mut at = 0;
        // Line 0 is the header, so the event numbered `seq` is line `seq + 1`.
        let mut line_no = 0;
        while at < bytes.len() {
            // A frame that is cut short, or is no frame, ends what can be read.
            let Ok(size) = zstd::zstd_safe::find_frame_compressed_size(&bytes[at..]) else { break };
            let Some(text) = bytes.get(at..at + size).and_then(frame_text) else { break };
            // The harness writes whole lines into each frame.
            if !text.is_empty() && !text.ends_with('\n') {
                break;
            }
            // A frame is taken whole or not at all: one line that is not as expected ends the record before it.
            let mut found = Vec::new();
            let mut head = None;
            let mut lines = 0;
            let whole = text.lines().filter(|line| !line.is_empty()).all(|line| {
                lines += 1;
                if line_no + lines == 1 {
                    head = serde_json::from_str::<Value>(line).ok().and_then(|value| match value {
                        Value::Object(fields) => Some(fields),
                        _ => None,
                    });
                    return head.is_some();
                }
                // Events are numbered in order with nothing left out.
                match serde_json::from_str::<Head>(line) {
                    Ok(event) if event.seq == (events.len() + found.len()) as u64 => {
                        let note = NOTED.contains(&event.kind.as_str()).then(|| note_of(&event.kind, line)).flatten();
                        found.push(Event { turn_start: event.kind == "turn/start", turn_end: event.kind == "turn/end", time: event.time, note });
                        true
                    }
                    _ => false,
                }
            });
            if !whole {
                break;
            }
            if head.is_some() {
                header = head;
            }
            events.extend(found);
            frames.push(Frame { start: at, end: at + size, first: line_no, lines });
            line_no += lines;
            at += size;
        }

        let header = header.ok_or(OTHER_FORM)?;
        let known = header.get("type").and_then(Value::as_str) == Some("session")
            && header.get("version").and_then(Value::as_u64) == Some(FORMAT)
            && header.get("id").and_then(Value::as_str) == Some(session)
            && header.get("isSeeded").is_some_and(Value::is_boolean);
        if !known {
            return Err(OTHER_FORM.into());
        }
        Ok(Self { dir, bytes, frames, header, events })
    }

    /// Where the last finished turn ends: the `seq` of its `turn/end`.
    pub(super) fn leaf(&self) -> Option<u64> {
        self.events.iter().rposition(|event| event.turn_end).map(|seq| seq as u64)
    }

    /// What the harness compacted in the turn that ends at `leaf` (the `seq` of its
    /// `turn/end`): about how many tokens each compaction summed up, if it said, oldest first.
    /// One that failed is left out.
    pub(super) fn compacted_in(&self, leaf: u64) -> Vec<Option<u64>> {
        let end = (leaf as usize + 1).min(self.events.len());
        let start = self.events[..end].iter().rposition(|event| event.turn_start).unwrap_or(0);
        let mut summed: Vec<(&str, Option<u64>)> = Vec::new();
        let mut done = Vec::new();
        for event in &self.events[start..end] {
            match &event.note {
                Some(Note::Summed { id, tokens }) => summed.push((id, *tokens)),
                Some(Note::Ended { id, failed }) => {
                    if let Some(at) = summed.iter().position(|(open, _)| open == id) {
                        let (_, tokens) = summed.remove(at);
                        if !failed {
                            done.push(tokens);
                        }
                    }
                }
                _ => {}
            }
        }
        done
    }

    /// What a reply may write, as the requests are set up now, if the record says.
    pub(super) fn reserve(&self) -> Option<u64> {
        self.events.iter().rev().find_map(|event| match event.note {
            Some(Note::Reserve(reserve)) => Some(reserve),
            _ => None,
        })?
    }

    /// The window of the model the session is on now, if the record says.
    pub(super) fn window(&self) -> Option<u64> {
        self.events.iter().rev().find_map(|event| match event.note {
            Some(Note::Window(window)) => Some(window),
            _ => None,
        })?
    }

    /// Where a fork is cut: at `point`, which has to be a turn's end, or with none given
    /// after the last turn that finished.
    pub(super) fn boundary(&self, point: Option<u64>) -> Result<u64, String> {
        match point {
            Some(seq) if self.events.get(seq as usize).is_some_and(|event| event.turn_end) => Ok(seq),
            Some(_) => Err(NOT_A_TURN_END.into()),
            None => self.leaf().ok_or_else(|| NOTHING_FINISHED.into()),
        }
    }

    /// The file of a copy cut at `boundary`, under the id `id`: the header, the events up to
    /// the boundary, and the mark the harness's own fork puts after what was inherited.
    fn copy(&self, boundary: u64, id: &str) -> Result<Vec<u8>, String> {
        let last_line = boundary as usize + 1;
        let mut header = self.header.clone();
        header.insert("id".into(), json!(id));
        header.insert("isSeeded".into(), json!(true));
        header.insert("createdAt".into(), json!(now_ms()));
        // The harness's fork names no parent: the copy is a session of its own.
        header.remove("parentSession");
        let mut out = frame_of(&format!("{}\n", Value::Object(header)))?;

        for frame in &self.frames {
            if frame.lines == 0 || frame.first > last_line {
                continue;
            }
            // A frame of events that are all kept goes over as it is.
            if frame.first >= 1 && frame.first + frame.lines - 1 <= last_line {
                out.extend_from_slice(&self.bytes[frame.start..frame.end]);
                continue;
            }
            // The header's frame, if it holds events too, and the frame the cut falls in.
            let text = frame_text(&self.bytes[frame.start..frame.end]).ok_or(OTHER_FORM)?;
            let mut part = String::new();
            for (offset, line) in text.lines().filter(|line| !line.is_empty()).enumerate() {
                let line_no = frame.first + offset;
                if line_no == 0 || line_no > last_line {
                    continue;
                }
                part.push_str(line);
                part.push('\n');
                if part.len() >= FRAME {
                    out.extend(frame_of(&part)?);
                    part.clear();
                }
            }
            if !part.is_empty() {
                out.extend(frame_of(&part)?);
            }
        }

        let mark = json!({
            "type": "session/end-seed",
            "seq": boundary + 1,
            "time": self.events[boundary as usize].time,
            "data": { "inherited": true },
        });
        out.extend(frame_of(&format!("{mark}\n"))?);
        Ok(out)
    }

    /// Makes a copy of the session cut at `point` (see `boundary`), as a session of its own
    /// beside this one. The parent's file is only read.
    pub(super) fn fork(&self, point: Option<u64>) -> Result<Forked, String> {
        let boundary = self.boundary(point)?;
        let id = new_id();
        let content = self.copy(boundary, &id)?;
        let project = self.dir.parent().ok_or(NO_RECORD)?;
        let dir = project.join(&id);
        let written = publish(&dir, &content);
        if let Err(err) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("Could not write the copy of the conversation: {err}"));
        }
        Ok(Forked { id, dir })
    }
}

/// Puts a session's file in place the way the harness does: written under another name,
/// and given its own only once it is whole. The harness skips a folder with no record yet.
fn publish(dir: &Path, content: &[u8]) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut make = std::fs::DirBuilder::new();
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        make.mode(0o700);
        open.mode(0o600);
    }
    make.create(dir)?;
    let place = dir.join(FILE);
    let unfinished = dir.join(format!("{FILE}.{}.tmp", &new_id().replace('-', "")[..12]));
    let mut file = open.open(&unfinished)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    // A link, not a rename: it never takes the place of a record that is there.
    std::fs::hard_link(&unfinished, &place)?;
    let _ = std::fs::remove_file(&unfinished);
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A harness home in a folder of its own, removed when the test is over.
    pub(in crate::dsh) struct Home(pub PathBuf);

    impl Home {
        pub(in crate::dsh) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("ruddy-dsh-record-{}", new_id()));
            std::fs::create_dir_all(dir.join("sessions/--project--")).unwrap();
            Self(dir)
        }

        /// Writes a session from frames of lines. The first line of the first frame is the header.
        pub(in crate::dsh) fn write(&self, id: &str, frames: &[Vec<String>]) -> PathBuf {
            write_session(&self.0, id, frames)
        }
    }

    /// Writes a session into a harness home, in place of what was there. Returns its folder.
    pub(in crate::dsh) fn write_session(home: &Path, id: &str, frames: &[Vec<String>]) -> PathBuf {
        let dir = home.join("sessions/--project--").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = Vec::new();
        for lines in frames {
            bytes.extend(frame_of(&lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap());
        }
        // In one step, as the harness's appends are: a reader finds the old record or the new one.
        std::fs::write(dir.join("being-written"), bytes).unwrap();
        std::fs::rename(dir.join("being-written"), dir.join(FILE)).unwrap();
        dir
    }

    /// The folder the harness keeps a session in.
    pub(in crate::dsh) fn dir_of(home: &Path, id: &str) -> PathBuf {
        folder(home, id).expect("the session has a folder")
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(in crate::dsh) fn header(id: &str) -> String {
        json!({ "type": "session", "version": 4, "id": id, "createdAt": 1795854236430u64, "cwd": "/project", "isSeeded": false, "delegationDepth": 0 })
            .to_string()
    }

    fn event(seq: u64, kind: &str, data: Value) -> String {
        json!({ "type": kind, "seq": seq, "time": 1795854236000u64 + seq, "data": data }).to_string()
    }

    /// The events of `turns` finished turns, as the harness writes them: three events to begin
    /// with and seven a turn, so turn n ends at seq 7n + 2. Each turn's message says `word<n>`.
    pub(in crate::dsh) fn turns(turns: u64) -> Vec<Vec<String>> {
        let mut frames = vec![vec![event(0, "permission/preset", json!({ "preset": "workspace-write" }))]];
        frames[0].push(event(1, "sandbox/mode", json!({ "mode": "workspace-write" })));
        frames[0].push(event(2, "approval/policy", json!({ "policy": "ask" })));
        let mut seq = 3;
        for turn in 1..=turns {
            let said = json!({ "content": [{ "type": "text", "text": format!("word{turn}") }], "role": "user" });
            let mut next = |kind: &str, data: Value| {
                seq += 1;
                event(seq - 1, kind, data)
            };
            // The harness writes a turn in batches: its start, then its end.
            frames.push(vec![
                next("agent/inbox/spliced", json!({ "inserted": [said.clone()] })),
                next("turn/start", json!({ "turn": turn })),
                next("step/start", json!({ "turn": turn, "step": 1 })),
                next("user/message", said),
            ]);
            frames.push(vec![
                next("assistant/message", json!({ "turn": turn, "step": 1 })),
                next("step/end", json!({ "turn": turn, "step": 1 })),
                next("turn/end", json!({ "turn": turn, "reason": { "kind": "completed" } })),
            ]);
        }
        frames
    }

    pub(in crate::dsh) fn session(id: &str, count: u64) -> Vec<Vec<String>> {
        let mut frames = vec![vec![header(id)]];
        frames.extend(turns(count));
        frames
    }

    /// Every line of a session's file, the header first.
    pub(in crate::dsh) fn lines_of(dir: &Path) -> Vec<Value> {
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        let text = String::from_utf8(zstd::stream::decode_all(&bytes[..]).unwrap()).unwrap();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    #[test]
    fn the_last_finished_turn_is_where_a_record_stands() {
        let home = Home::new();
        home.write("three", &session("three", 3));
        let record = Record::read(&home.0, "three").unwrap();
        assert_eq!(record.events.len(), 24);
        // Turn 1 ends at seq 9, turn 2 at 16, turn 3 at 23.
        assert_eq!(record.leaf(), Some(23));
        assert_eq!(record.boundary(None), Ok(23));
        assert_eq!(record.boundary(Some(16)), Ok(16));
        // Only a turn's end is a place to cut.
        assert_eq!(record.boundary(Some(15)), Err(NOT_A_TURN_END.to_string()));
        assert_eq!(record.boundary(Some(99)), Err(NOT_A_TURN_END.to_string()));

        home.write("none", &session("none", 0));
        let record = Record::read(&home.0, "none").unwrap();
        assert_eq!(record.leaf(), None);
        assert_eq!(record.boundary(None), Err(NOTHING_FINISHED.to_string()));
    }

    #[test]
    fn a_fork_is_the_events_up_to_a_turns_end_and_the_inherited_mark() {
        let home = Home::new();
        let parent_dir = home.write("parent", &session("parent", 3));
        let before = std::fs::read(parent_dir.join(FILE)).unwrap();
        let parent = Record::read(&home.0, "parent").unwrap();

        let forked = parent.fork(Some(16)).unwrap();
        assert_eq!(forked.dir, parent_dir.parent().unwrap().join(&forked.id));
        let lines = lines_of(&forked.dir);
        // The header, events 0 to 16, and the mark.
        assert_eq!(lines.len(), 1 + 17 + 1);
        assert_eq!(lines[0]["id"], json!(forked.id));
        assert_eq!(lines[0]["isSeeded"], json!(true));
        assert_eq!(lines[0]["version"], json!(4));
        assert_eq!(lines[0]["cwd"], json!("/project"));
        assert_ne!(lines[0]["createdAt"], json!(1795854236430u64));
        let parents = lines_of(&parent_dir);
        assert_eq!(lines[1..18], parents[1..18], "the events go over as they are");
        assert_eq!(lines[17]["type"], json!("turn/end"));
        assert_eq!(lines[18], json!({ "type": "session/end-seed", "seq": 17, "time": lines[17]["time"], "data": { "inherited": true } }));
        // Nothing but the record is left in the folder, and the parent is as it was.
        let left: Vec<String> = std::fs::read_dir(&forked.dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, [FILE]);
        assert_eq!(std::fs::read(parent_dir.join(FILE)).unwrap(), before);

        // With no point it takes every finished turn.
        let whole = parent.fork(None).unwrap();
        let lines = lines_of(&whole.dir);
        assert_eq!(lines.len(), 1 + 24 + 1);
        assert_eq!(lines[25]["seq"], json!(24));
    }

    #[test]
    fn a_fork_can_be_forked_at_a_turn_it_inherited_or_one_of_its_own() {
        let home = Home::new();
        home.write("parent", &session("parent", 2));
        let fork = Record::read(&home.0, "parent").unwrap().fork(None).unwrap();
        // The harness carries the fork on: the mark is seq 17, and a third turn follows it.
        let mut lines: Vec<String> = lines_of(&fork.dir).iter().map(Value::to_string).collect();
        let more = [
            event(18, "turn/start", json!({ "turn": 3 })),
            event(19, "user/message", json!({ "role": "user" })),
            event(20, "turn/end", json!({ "turn": 3, "reason": { "kind": "completed" } })),
        ];
        lines.extend(more);
        home.write(&fork.id, &[vec![lines[0].clone()], lines[1..].to_vec()]);

        let record = Record::read(&home.0, &fork.id).unwrap();
        assert_eq!(record.leaf(), Some(20));
        // Cut at a turn that came from the parent: the same seq as in the parent.
        let early = record.fork(Some(9)).unwrap();
        let lines = lines_of(&early.dir);
        assert_eq!(lines.len(), 1 + 10 + 1);
        assert_eq!(lines.last().unwrap()["seq"], json!(10));
        // Cut after its own turn: the first fork's mark is among what is inherited.
        let late = record.fork(None).unwrap();
        let lines = lines_of(&late.dir);
        let marks: Vec<u64> = lines.iter().filter(|line| line["type"] == "session/end-seed").map(|line| line["seq"].as_u64().unwrap()).collect();
        assert_eq!(marks, [17, 21]);
    }

    #[test]
    fn a_frame_the_harness_is_still_writing_is_left_out() {
        let home = Home::new();
        let dir = home.write("live", &session("live", 2));
        // Half of one more frame, as a read in the middle of an append would find it.
        let more = frame_of(&format!("{}\n", event(17, "turn/start", json!({ "turn": 3 })))).unwrap();
        let mut bytes = std::fs::read(dir.join(FILE)).unwrap();
        bytes.extend_from_slice(&more[..more.len() / 2]);
        std::fs::write(dir.join(FILE), bytes).unwrap();

        let record = Record::read(&home.0, "live").unwrap();
        assert_eq!(record.events.len(), 17);
        assert_eq!(record.leaf(), Some(16));
        assert_eq!(lines_of(&record.fork(None).unwrap().dir).len(), 1 + 17 + 1);
    }

    #[test]
    fn a_cut_inside_a_frame_keeps_only_what_comes_before_it() {
        let home = Home::new();
        // Everything after the header in one frame, as a migrated record has it.
        let frames = session("packed", 3);
        let packed = vec![frames[0].clone(), frames[1..].concat()];
        home.write("packed", &packed);
        let forked = Record::read(&home.0, "packed").unwrap().fork(Some(9)).unwrap();
        let lines = lines_of(&forked.dir);
        assert_eq!(lines.len(), 1 + 10 + 1);
        assert_eq!(lines[10]["type"], json!("turn/end"));

        // And the header in one frame with the first events.
        let frames = session("joined", 3);
        let joined = vec![frames[..2].concat(), frames[2..].concat()];
        home.write("joined", &joined);
        let forked = Record::read(&home.0, "joined").unwrap().fork(Some(16)).unwrap();
        let lines = lines_of(&forked.dir);
        assert_eq!(lines.len(), 1 + 17 + 1);
        assert_eq!(lines.iter().filter(|line| line["type"] == "session").count(), 1);
    }

    #[test]
    fn a_record_ruddy_does_not_know_is_refused_and_nothing_is_written() {
        let home = Home::new();
        let project = home.0.join("sessions/--project--");
        let count = || std::fs::read_dir(&project).unwrap().count();

        assert_eq!(Record::read(&home.0, "missing").err(), Some(NO_RECORD.to_string()));
        assert_eq!(Record::read(&home.0, "../sessions").err(), Some(NO_RECORD.to_string()));

        // A later version of the format: another file name, or another number in the header.
        let dir = home.write("renamed", &session("renamed", 1));
        std::fs::rename(dir.join(FILE), dir.join("session.v5.jsonl.zstd")).unwrap();
        assert_eq!(Record::read(&home.0, "renamed").err(), Some(OTHER_FORM.to_string()));
        let newer = header("newer").replace("\"version\":4", "\"version\":5");
        let mut frames = session("newer", 1);
        frames[0] = vec![newer];
        home.write("newer", &frames);
        assert_eq!(Record::read(&home.0, "newer").err(), Some(OTHER_FORM.to_string()));

        // A folder whose record says it is another session's: what a bare copy of a folder is.
        home.write("copied", &session("original", 1));
        assert_eq!(Record::read(&home.0, "copied").err(), Some(OTHER_FORM.to_string()));

        // Events that are not numbered in order end the record where they stop being so.
        let mut frames = session("gap", 2);
        frames[4] = vec![event(99, "turn/start", json!({ "turn": 2 }))];
        home.write("gap", &frames);
        let record = Record::read(&home.0, "gap").unwrap();
        assert_eq!(record.leaf(), Some(9));
        assert_eq!(record.boundary(Some(16)), Err(NOT_A_TURN_END.to_string()));

        let before = count();
        home.write("unfinished", &session("unfinished", 0));
        assert_eq!(Record::read(&home.0, "unfinished").unwrap().fork(None).err(), Some(NOTHING_FINISHED.to_string()));
        assert_eq!(count(), before + 1, "only the session the test wrote was added");
    }

    #[test]
    fn what_the_harness_compacted_in_a_turn_and_what_it_measures_by_are_read() {
        let home = Home::new();
        let mut frames = session("squeeze", 1);
        let compaction = |id: &str| json!({ "compactionId": id, "turn": 2 });
        frames.push(vec![
            event(10, "turn/start", json!({ "turn": 2 })),
            event(11, "request/context", json!({ "provider": "deepseek", "model": "deepseek-v4-pro", "contextWindow": 1_048_576 })),
            event(12, "request/header", json!({ "header": { "config": { "maxTokens": 256_000 } }, "reason": "initial" })),
            event(13, "compaction/start", compaction("c1")),
            event(14, "compaction/summary", json!({ "compactionId": "c1", "summary": "PRIOR", "shadowedTokenCount": 120_000 })),
            event(15, "compaction/end", compaction("c1")),
        ]);
        frames.push(vec![
            // One that failed, and one that did not say how much it summed up.
            event(16, "compaction/start", compaction("c2")),
            event(17, "compaction/summary", json!({ "compactionId": "c2", "summary": "PRIOR", "shadowedTokenCount": 5 })),
            event(18, "compaction/end", json!({ "compactionId": "c2", "turn": 2, "error": { "message": "no" } })),
            event(19, "compaction/start", compaction("c3")),
            event(20, "compaction/summary", json!({ "compactionId": "c3", "summary": "PRIOR" })),
            event(21, "compaction/end", compaction("c3")),
            event(22, "turn/end", json!({ "turn": 2, "reason": { "kind": "completed" } })),
        ]);
        home.write("squeeze", &frames);
        let record = Record::read(&home.0, "squeeze").unwrap();
        assert_eq!(record.leaf(), Some(22));
        assert_eq!(record.compacted_in(22), [Some(120_000), None]);
        assert!(record.compacted_in(9).is_empty(), "the first turn compacted nothing");
        assert_eq!((record.window(), record.reserve()), (Some(1_048_576), Some(256_000)));

        // A later setup that names no limit leaves what a reply may write unknown.
        frames.push(vec![event(23, "request/header", json!({ "header": { "config": {} }, "reason": "change" }))]);
        home.write("squeeze", &frames);
        let record = Record::read(&home.0, "squeeze").unwrap();
        assert_eq!((record.window(), record.reserve()), (Some(1_048_576), None));
        home.write("plain", &session("plain", 2));
        let record = Record::read(&home.0, "plain").unwrap();
        assert_eq!((record.compacted_in(16), record.window(), record.reserve()), (vec![], None, None));
    }
}
