//! Files Claude Code delivered with SendUserFile, from the tool's receipt.
//! Ruddy previews the local files when it can. The upload stays with Claude Code.

use crate::model::Item;
use crate::{AppState, context, pictures, update_thread};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use tauri::{AppHandle, Manager, Runtime};

pub const TOOL: &str = "SendUserFile";

/// Claude Code puts the receipt beside the result, using a different key on disk.
/// If several tools returned together, use each result's own text instead.
pub fn receipt(event: &Value, count: usize) -> Option<&[Value]> {
    if count != 1 {
        return None;
    }
    ["tool_use_result", "toolUseResult"]
        .iter()
        .find_map(|key| event[key]["attachments"].as_array().map(Vec::as_slice))
}

fn local_path(path: &str) -> Option<String> {
    (Path::new(path).is_absolute() && !path.contains('\0')).then(|| path.to_owned())
}

/// Only a file with an upload ID was delivered. A single call can succeed for
/// some files and fail for others, even when its tool result has no error flag.
pub fn delivered(
    receipt: Option<&[Value]>,
    result: &pictures::StepResult<'_>,
) -> Option<Vec<String>> {
    if let Some(files) = receipt {
        return Some(
            files
                .iter()
                .filter_map(|file| {
                    file["file_uuid"].as_str().filter(|id| !id.is_empty())?;
                    local_path(file["path"].as_str()?)
                })
                .collect(),
        );
    }
    if result.failed {
        return Some(Vec::new());
    }
    let files: Vec<String> = result
        .texts
        .iter()
        .flat_map(|text| text.lines())
        .filter_map(|line| {
            let (path, id) = line.trim_start().rsplit_once(" → file_uuid: ")?;
            uuid::Uuid::parse_str(id.trim()).ok()?;
            local_path(path)
        })
        .collect();
    (!files.is_empty()).then_some(files)
}

pub fn keep(summary: &mut String, sent_files: &mut Option<Vec<String>>, paths: Vec<String>) {
    *summary = match paths.len() {
        0 => "No files delivered".into(),
        1 => "Sent 1 file".into(),
        count => format!("Sent {count} files"),
    };
    *sent_files = Some(paths);
}

/// Old Ruddy versions saved the step ID but omitted its receipt. Only read
/// results for those steps from the corresponding Claude Code session record.
fn read_receipts(record: &Path, mut waiting: HashSet<String>) -> HashMap<String, Vec<String>> {
    let mut found = HashMap::new();
    let Ok(file) = File::open(record) else {
        return found;
    };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !line.contains("\"tool_result\"") || !waiting.iter().any(|id| line.contains(id)) {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if event["type"] != "user" || event["isSidechain"] == true {
            continue;
        }
        let results = pictures::results(&event);
        let receipt = receipt(&event, results.len());
        for result in &results {
            if waiting.contains(result.step)
                && let Some(files) = delivered(receipt, result)
            {
                waiting.remove(result.step);
                found.insert(result.step.to_owned(), files);
            }
        }
        if waiting.is_empty() {
            break;
        }
    }
    found
}

pub fn backfill<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let pending: Vec<(String, String, HashSet<String>)> = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            store
                .data
                .threads
                .iter()
                .filter(|thread| thread.agent == "claude")
                .filter_map(|thread| {
                    let session = thread.session_id.clone()?;
                    let steps: HashSet<String> = thread
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            Item::Tool {
                                id,
                                name,
                                sent_files: None,
                                ..
                            } if name == TOOL => Some(id.clone()),
                            _ => None,
                        })
                        .collect();
                    (!steps.is_empty()).then(|| (thread.id.clone(), session, steps))
                })
                .collect()
        };

        let mut found = HashMap::new();
        for (_, session, steps) in &pending {
            // A fork can carry steps from its parent, with the same IDs.
            let waiting: HashSet<_> = steps
                .iter()
                .filter(|id| !found.contains_key(*id))
                .cloned()
                .collect();
            if !waiting.is_empty()
                && let Some(record) = context::claude_record(session)
            {
                found.extend(read_receipts(&record, waiting));
            }
        }
        if found.is_empty() {
            return;
        }

        for (thread_id, _, steps) in pending {
            if steps.iter().any(|id| found.contains_key(id)) {
                update_thread(&app, &thread_id, false, |thread| {
                    for item in &mut thread.items {
                        if let Item::Tool {
                            id,
                            name,
                            summary,
                            sent_files,
                            ..
                        } = item
                            && name == TOOL
                            && sent_files.is_none()
                            && let Some(paths) = found.get(id)
                        {
                            keep(summary, sent_files, paths.clone());
                        }
                    }
                });
            }
        }
        app.state::<AppState>().store.lock().unwrap().save();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const UPLOAD: &str = "ff29f99e-1edd-48cf-b14e-a046bd68fab0";

    fn path(name: &str) -> String {
        std::env::temp_dir().join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn a_partial_delivery_keeps_only_files_with_upload_ids() {
        let sheet = path("paintings #1.jpg");
        let event = json!({
            "type": "user",
            "message": { "content": [{ "type": "tool_result", "tool_use_id": "send", "content": "1 file delivered to user." }] },
            "tool_use_result": { "attachments": [
                { "path": path("review.mp4"), "upload_error_code": "file_too_large" },
                { "path": &sheet, "file_uuid": UPLOAD },
                { "path": "not-a-local-path.jpg", "file_uuid": UPLOAD }
            ] },
        });
        let results = pictures::results(&event);
        assert_eq!(
            delivered(receipt(&event, results.len()), &results[0]).unwrap(),
            [sheet]
        );
    }

    #[test]
    fn an_old_record_recovers_the_receipts_for_known_steps() {
        let record =
            std::env::temp_dir().join(format!("ruddy-receipts-{}.jsonl", crate::model::new_id()));
        let diagram = path("diagram.mp4");
        let sheet = path("sheet.jpg");
        let retry = path("reel small.mp4");
        let lines = [
            json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "first", "content": "2 files delivered to user." }
            ] }, "toolUseResult": { "attachments": [
                { "path": path("reel.mp4"), "upload_error_code": "file_too_large" },
                { "path": &diagram, "file_uuid": UPLOAD },
                { "path": &sheet, "file_uuid": UPLOAD }
            ] } }),
            json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "retry", "content": [{ "type": "text", "text": format!("1 file delivered to user.\n  {retry} → file_uuid: {UPLOAD}") }] },
                { "type": "tool_result", "tool_use_id": "unrelated", "content": format!("  {} → file_uuid: {UPLOAD}", path("other.jpg")) }
            ] } }),
        ];
        std::fs::write(
            &record,
            lines
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let found = read_receipts(&record, HashSet::from(["first".into(), "retry".into()]));
        std::fs::remove_file(record).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found["first"], [diagram, sheet]);
        assert_eq!(found["retry"], [retry]);
    }
}
