//! `/loop`: a message Ruddy sends again on a timer, the same for every agent.
//!
//! The loop belongs to a thread and is kept with it. It counts down only while
//! Ruddy is open and the thread is idle: a message that falls due while the agent
//! works goes out when the agent is done. Closing Ruddy, pressing Stop or a run
//! that fails holds the loop, and it says so until it is carried on or stopped.
//! An agent's own loop would not do: a run in Ruddy is one process per turn, and
//! Claude Code's timer dies with its process.

use crate::model::{Repeat, RunOptions, Status, Thread};
use crate::{update_thread, AppState, Choice, How};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime};

/// The least and the most seconds between two sendings. The window asks for ten minutes when
/// the message names no time of its own.
pub const SHORTEST: u64 = 60;
pub const LONGEST: u64 = 7 * 24 * 60 * 60;

/// Why a loop is held.
pub const CLOSED: &str = "closed";
pub const STOPPED: &str = "stopped";
pub const FAILED: &str = "failed";

/// The words `by` carries on a message the loop sent itself.
pub const BY: &str = "loop";

/// Starts a loop on the thread with a message that has just been put in it: the first sending.
pub fn begin(thread: &mut Thread, text: &str, asked: u64, options: &RunOptions, now: u64) {
    let every = asked.clamp(SHORTEST, LONGEST);
    thread.repeat = Some(Repeat {
        text: text.to_string(),
        every,
        next_at: now + every * 1000,
        runs: 1,
        since: now,
        held: None,
        options: options.clone(),
    });
}

/// Holds a loop that is counting down. One that is held already keeps its first reason.
pub fn hold(thread: &mut Thread, why: &str) {
    if let Some(repeat) = thread.repeat.as_mut().filter(|repeat| repeat.held.is_none()) {
        repeat.held = Some(why.to_string());
    }
}

/// Whether the loop's message goes out now: its time has come and nothing is running.
pub fn due(thread: &Thread, now: u64) -> bool {
    thread.status == Status::Idle && thread.repeat.as_ref().is_some_and(|repeat| repeat.held.is_none() && repeat.next_at <= now)
}

/// What the strip's buttons do to a loop.
pub fn act(thread: &mut Thread, action: &str, now: u64) -> Result<(), String> {
    let Some(repeat) = thread.repeat.as_mut() else {
        return Err("This thread has no loop.".into());
    };
    match action {
        "loop-stop" => thread.repeat = None,
        // Sent at the next tick, if the thread is idle then; a held loop counts down again from there.
        "loop-now" => {
            repeat.held = None;
            repeat.next_at = now;
        }
        "loop-resume" => {
            repeat.held = None;
            repeat.next_at = now + repeat.every * 1000;
        }
        _ => return Err("Ruddy does not know that.".into()),
    }
    Ok(())
}

/// Sends every loop's message whose time has come, and holds the loops of threads that failed.
/// Returns how many it sent.
pub fn tick<R: Runtime>(app: &AppHandle<R>, now: u64) -> usize {
    let state = app.state::<AppState>();
    let (send, failed): (Vec<_>, Vec<_>) = {
        let store = state.store.lock().unwrap();
        let send = store
            .data
            .threads
            .iter()
            .filter(|thread| due(thread, now))
            .filter_map(|thread| {
                let repeat = thread.repeat.as_ref()?;
                Some((thread.id.clone(), thread.project_id.clone(), repeat.text.clone(), repeat.options.clone()))
            })
            .collect();
        let failed = store
            .data
            .threads
            .iter()
            .filter(|thread| thread.status == Status::Failed && thread.repeat.as_ref().is_some_and(|repeat| repeat.held.is_none()))
            .map(|thread| thread.id.clone())
            .collect();
        (send, failed)
    };
    for id in failed {
        update_thread(app, &id, true, |thread| hold(thread, FAILED));
    }
    let mut sent = 0;
    for (id, project, text, options) in send {
        // Counted before it is sent, so a slow start is not taken for a missed beat.
        update_thread(app, &id, true, |thread| {
            if let Some(repeat) = thread.repeat.as_mut() {
                repeat.runs += 1;
                repeat.next_at = now + repeat.every * 1000;
            }
        });
        let how = How { by: Some(BY.to_string()), ..Default::default() };
        match crate::dispatch_as(app, &project, &text, Choice::Resume { thread_id: id.clone() }, options, Vec::new(), how) {
            Ok(_) => sent += 1,
            Err(err) => update_thread(app, &id, true, |thread| {
                hold(thread, FAILED);
                thread.notice(format!("The loop could not send its message: {err}"));
            }),
        }
    }
    sent
}

/// Looks at the loops once a second, for as long as Ruddy runs.
pub fn start<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        tick(&app, crate::model::now_ms());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Item, Repeat};

    fn a_thread() -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "claude", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap()
    }

    #[test]
    fn a_loop_is_due_only_when_its_time_has_come_and_the_thread_is_idle() {
        let mut thread = a_thread();
        assert!(!due(&thread, 1_000_000), "no loop, nothing due");
        begin(&mut thread, "check the build", 5, &RunOptions::default(), 1_000);
        let repeat = thread.repeat.clone().unwrap();
        // Five seconds was asked for; a minute is the least there is.
        assert_eq!((repeat.every, repeat.next_at, repeat.runs, repeat.since), (SHORTEST, 61_000, 1, 1_000));
        assert!(!due(&thread, 60_999) && due(&thread, 61_000));
        thread.status = Status::Working;
        assert!(!due(&thread, 999_000), "it waits for the agent");
        thread.status = Status::Idle;
        hold(&mut thread, STOPPED);
        hold(&mut thread, FAILED);
        assert_eq!(thread.repeat.as_ref().unwrap().held.as_deref(), Some(STOPPED), "the first reason is kept");
        assert!(!due(&thread, 999_000), "a held loop sends nothing");
        begin(&mut thread, "again", u64::MAX, &RunOptions::default(), 0);
        assert_eq!(thread.repeat.as_ref().unwrap().every, LONGEST);
    }

    #[test]
    fn the_strip_stops_a_loop_sends_it_now_and_carries_it_on() {
        let mut thread = a_thread();
        assert!(act(&mut thread, "loop-now", 0).is_err());
        begin(&mut thread, "check the build", 120, &RunOptions::default(), 0);
        hold(&mut thread, CLOSED);
        act(&mut thread, "loop-resume", 50_000).unwrap();
        let repeat: Repeat = thread.repeat.clone().unwrap();
        assert_eq!((repeat.held, repeat.next_at), (None, 170_000));
        hold(&mut thread, STOPPED);
        act(&mut thread, "loop-now", 60_000).unwrap();
        assert!(due(&thread, 60_000));
        assert!(act(&mut thread, "loop-dance", 0).is_err());
        act(&mut thread, "loop-stop", 0).unwrap();
        assert!(thread.repeat.is_none() && thread.items.iter().all(|item| !matches!(item, Item::Notice { .. })));
    }
}
