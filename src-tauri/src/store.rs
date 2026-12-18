//! Projects and threads, kept in one JSON file in Ruddy’s folder (`~/.ruddy`).

use crate::model::{ApprovalState, GoalState, Item, Project, Status, Thread};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
pub struct Data {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub threads: Vec<Thread>,
    /// The usual team: who Ruddy may ask and for what (`team.rs`). None until the user sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<crate::team::Team>,
    /// A project's own usual team, by project id, where it has one. Others use `team`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_teams: std::collections::BTreeMap<String, crate::team::Team>,
}

pub struct Store {
    file: PathBuf,
    pub data: Data,
}

/// What a thread that was at work says once Ruddy opens again: its run ended with Ruddy, not by itself.
pub const CLOSED: &str = "Ruddy was closed while this was running.";

impl Store {
    pub fn load(file: PathBuf) -> Self {
        let mut data: Data = fs::read_to_string(&file)
            .ok()
            .and_then(|text| match serde_json::from_str(&text) {
                Ok(data) => Some(data),
                Err(err) => {
                    // Keep the unreadable file so nothing is lost by the next save.
                    let backup = file.with_extension("json.unreadable");
                    eprintln!("ruddy: {} is unreadable ({err}); kept as {}", file.display(), backup.display());
                    let _ = fs::copy(&file, backup);
                    None
                }
            })
            .unwrap_or_default();

        // Runs do not survive a restart: nothing is working or waiting any more.
        for thread in &mut data.threads {
            if matches!(thread.status, Status::Working | Status::Waiting) {
                thread.status = Status::Idle;
                thread.notice(CLOSED);
            }
            expire_approvals(thread);
            // What an agent left running in the background went with its run.
            thread.background_gone(crate::model::now_ms());
            // ...so nothing still waiting for the agent will be read.
            thread.settle_follow_ups(false);
            // A loop counts down only while Ruddy is open, and a goal needs its agent at work.
            // Both are kept, held, and say why.
            crate::loops::hold(thread, crate::loops::CLOSED);
            if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
                goal.state = GoalState::Paused;
                goal.note = Some("Ruddy was closed while the agent was at work on it.".into());
            }
        }
        // A usual team saved before an agent came to Ruddy never said what that agent is for.
        if let Some(team) = data.team.as_mut() {
            crate::team::add_new_agents(team);
        }
        for team in data.project_teams.values_mut() {
            crate::team::add_new_agents(team);
        }
        Self { file, data }
    }

    pub fn save(&self) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.file.parent() {
                fs::create_dir_all(dir)?;
            }
            let tmp = self.file.with_extension("json.tmp");
            fs::write(&tmp, serde_json::to_vec_pretty(&self.data)?)?;
            fs::rename(tmp, &self.file)
        };
        if let Err(err) = write() {
            eprintln!("ruddy: could not save {}: {err}", self.file.display());
        }
    }
}

pub fn expire_approvals(thread: &mut Thread) {
    for item in &mut thread.items {
        if let Item::Approval { state, .. } = item {
            if *state == ApprovalState::Pending {
                *state = ApprovalState::Expired;
            }
        }
    }
}
