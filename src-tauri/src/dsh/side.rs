//! A question on the side, asked in a copy of the conversation.
//!
//! The harness has no side question on either interface. So Ruddy copies the conversation the
//! way it makes a fork (`record.rs`), up to the last turn that ended, which works while a turn
//! runs in the thread's own process. The copy is put in Read only through the harness's other
//! interface, as a session carried on in another mode is, so the harness asks before any change
//! and every step it asks to take is refused. A process of its own asks the question there. The
//! copy's folder, which Ruddy wrote, is taken away afterwards.

use super::{hello, launch_in, record, route_patch, set_mode, usual_model, Route, Settings, SHIPPED};
use crate::model::RunOptions;
use crate::side::{Acp, Process};
use serde_json::json;
use std::path::Path;
use std::time::Instant;

/// The mode the copy is put in: it reads, and asks before each change.
const MODE: &str = "read-only";
const NAME: &str = "DeepSeek Harness";

/// Asks `question` in a copy of `session`, on the thread's model, and returns the answer. The
/// copy is taken away afterwards, answered or not.
pub fn ask(cwd: &str, session: &str, model: Option<&str>, question: &str) -> Result<String, String> {
    let deadline = Instant::now() + crate::side::PATIENCE;
    let launch = launch_in(cwd)?;
    let options = RunOptions { model: model.map(str::to_string), ..Default::default() };
    let route = Settings::from(&options, launch.model.clone().or_else(usual_model))?.route;
    let home = launch.home().ok_or("Ruddy could not find where DeepSeek Harness keeps its conversations.")?;
    let copy = record::Record::read(&home, session)?.fork(None)?;
    let answer = (|| {
        let mode_route = route.clone().or_else(|| Route::of(SHIPPED.0, SHIPPED.1)).ok_or("DeepSeek Harness has no model to run on.")?;
        set_mode(&launch, cwd, &copy.id, MODE, &mode_route)?;
        let patches = match &route {
            Some(route) => vec![route_patch(route)?],
            None => Vec::new(),
        };
        let mut process = Process::start(launch.command("acp", Path::new(cwd), &patches), NAME)?;
        let (out, said) = process.talk();
        let mut talk = Acp::new(out, said, deadline, NAME);
        let answer = talk
            .ask("initialize", hello())
            .and_then(|_| talk.ask("session/resume", json!({ "sessionId": copy.id, "cwd": cwd, "mcpServers": [] })))
            .and_then(|_| {
                talk.hear(&copy.id);
                talk.answer(question)
            });
        process.end();
        answer
    })();
    let _ = std::fs::remove_dir_all(&copy.dir);
    answer
}
