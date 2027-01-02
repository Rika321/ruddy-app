//! `/status`, `/usage` and `/mcp`: what an agent says of itself and of a thread, shown in a
//! card over the composer. No message is sent, no model is called, and nothing joins
//! the thread.
//!
//! Claude Code has requests for it (`get_status`, `get_context_usage`, `get_usage`),
//! which a run that is at work answers between its steps, and an idle thread answers
//! from a process started for them (`runner::ask`). Codex is asked who is signed in
//! and how much of the plan is used; how much a thread has used it says by itself
//! after every reply, and Ruddy keeps the last count with the thread (`Thread::tokens`).
//! DeepSeek Harness says how full the context is after every reply, which is kept the same
//! way; who is signed in is what Settings shows of it.
//! `/mcp` is the agent's MCP servers and how each one stands: Claude Code has a request for it
//! (`mcp_status`), Codex another (`mcpServerStatus/list`), and Antigravity and Pi a command.
//! The window puts what Ruddy itself knows in front: the model, level and mode picked.

use crate::model::{GoalState, Status, Thread, Tokens};
use crate::runner::tokens;
use crate::{agents, agy, codex, context, dsh, grok, pi, runner, update_thread, update_threads, AppState};
use std::collections::BTreeMap;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// One line of a report: a name and what it is, or a sentence on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub value: String,
    /// How much of something is used, 0 to 100. Drawn as a bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// When it starts again from nothing, in milliseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

impl Row {
    fn new(label: &str, value: impl Into<String>) -> Self {
        Self { label: Some(label.to_string()), value: value.into(), ..Default::default() }
    }

    /// A sentence on its own.
    fn said(value: &str) -> Self {
        Self { value: value.to_string(), ..Default::default() }
    }

    /// So much of a limit used, and when it starts again.
    fn used(label: String, percent: f64, resets_at: Option<u64>) -> Self {
        let percent = percent.round().clamp(0.0, 100.0) as u8;
        Self { label: Some(label), value: format!("{percent}% used"), percent: Some(percent), resets_at }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub sections: Vec<Section>,
    /// For the Context card: how full the thread's context is, and what fills it where the agent says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<context::Figures>,
}

fn percent(part: u64, whole: u64) -> u8 {
    if whole == 0 {
        return 0;
    }
    ((part as f64 / whole as f64) * 100.0).round().clamp(0.0, 100.0) as u8
}

/// A name the agent writes for itself, as words: `weekly_scoped` is "Weekly scoped".
pub(crate) fn words(name: &str) -> String {
    let spaced = name.replace(['_', '-'], " ");
    let mut letters = spaced.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// Dollars as people write them. A cent is the least that is named.
fn dollars(amount: f64) -> String {
    if amount < 0.005 {
        "under $0.01".into()
    } else {
        format!("${amount:.2}")
    }
}

/// A whole number with its thousands apart: 62,500.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Milliseconds since 1970 for a time written as `2026-12-04T17:00:00.394331+00:00`.
pub(crate) fn epoch_ms(written: &str) -> Option<u64> {
    let (date, time) = written.trim().split_once('T')?;
    let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    // The zone: Z, or how far ahead of or behind it the clock is.
    let (clock, ahead) = match time.strip_suffix('Z') {
        Some(clock) => (clock, 0),
        None => {
            let (clock, zone) = time.split_at(time.rfind(['+', '-'])?);
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let mut parts = zone[1..].split(':').map(|part| part.parse::<i64>().ok());
            (clock, sign * (parts.next()?? * 3600 + parts.next().flatten().unwrap_or(0) * 60))
        }
    };
    let mut parts = clock.split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next().unwrap_or("0").parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970, counted in years that begin in March so a leap day falls at the end.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let whole = days * 86_400 + hours * 3600 + minutes * 60 - ahead;
    u64::try_from(whole).ok().map(|secs| secs * 1000 + (seconds * 1000.0) as u64)
}

/// Rows of Claude Code's own status screen that say nothing in Ruddy: how the process was
/// reached, and the folder, which the window names itself.
const PASSED_OVER: [&str; 5] = ["cwd", "Peer address", "Session kind", "Anthropic base URL", "Auto mode server"];

/// Claude Code's status screen, as rows.
fn claude_status(body: &Value) -> Option<Section> {
    let rows: Vec<Row> = body["sections"]
        .as_array()?
        .iter()
        .flat_map(|section| section["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            let value = row["value"].as_str().map(str::trim).filter(|value| !value.is_empty())?;
            let label = row["label"].as_str().map(str::trim).filter(|label| !label.is_empty());
            if label.is_some_and(|label| PASSED_OVER.contains(&label)) {
                return None;
            }
            // The terminal ends some rows with the command that says more: "2 failed · /mcp".
            let value = value.rsplit_once(" · /").filter(|(_, command)| !command.contains(' ')).map_or(value, |(said, _)| said);
            Some(Row { label: label.map(str::to_string), value: value.to_string(), ..Default::default() })
        })
        .collect();
    (!rows.is_empty()).then(|| Section { title: "Claude Code".into(), rows })
}

/// How full Claude Code's context is, and what fills it, the largest first.
fn claude_context(body: &Value) -> Option<Section> {
    let used = body["totalTokens"].as_u64()?;
    let most = body["maxTokens"].as_u64().filter(|most| *most > 0)?;
    let mut rows = vec![Row {
        label: Some("In use".into()),
        value: format!("{} of {} tokens", tokens(used), tokens(most)),
        percent: Some(percent(used, most)),
        resets_at: None,
    }];
    let mut parts: Vec<(&str, u64)> = body["categories"]
        .as_array()
        .into_iter()
        .flatten()
        // What is held back for later, and the room that is left, fill nothing.
        .filter(|part| part["kind"] == "used" || (part["kind"].is_null() && part["isDeferred"] != true))
        .filter_map(|part| Some((part["name"].as_str()?, part["tokens"].as_u64().filter(|count| *count > 0)?)))
        .filter(|(name, _)| !matches!(*name, "Free space" | "Autocompact buffer"))
        .collect();
    parts.sort_by(|a, b| b.1.cmp(&a.1));
    rows.extend(parts.into_iter().map(|(name, count)| Row::new(name, tokens(count))));
    Some(Section { title: "Context".into(), rows })
}

/// What the session has used, as Claude Code counts it over all its turns.
fn claude_spent(session: &Value) -> Section {
    let models = session["model_usage"].as_object();
    let sum = |keys: &[&str]| -> u64 {
        models.into_iter().flat_map(|models| models.values()).map(|model| keys.iter().map(|key| model[*key].as_u64().unwrap_or(0)).sum::<u64>()).sum()
    };
    let read = sum(&["inputTokens", "cacheReadInputTokens", "cacheCreationInputTokens"]);
    let written = sum(&["outputTokens"]);
    let mut rows = Vec::new();
    if read + written > 0 {
        rows.push(Row::new("Tokens", format!("{} read · {} written", tokens(read), tokens(written))));
    }
    if let Some(cost) = session["total_cost_usd"].as_f64().filter(|cost| *cost > 0.0) {
        rows.push(Row::new("Cost at API prices", dollars(cost)));
    }
    let lines = |key: &str| session[key].as_u64().unwrap_or(0);
    if lines("total_lines_added") + lines("total_lines_removed") > 0 {
        rows.push(Row::new("Lines changed", format!("+{} −{}", lines("total_lines_added"), lines("total_lines_removed"))));
    }
    if rows.is_empty() {
        rows.push(Row::said("Claude Code has counted nothing for this thread yet."));
    }
    Section { title: "This thread".into(), rows }
}

/// How much of the plan is used, window by window, as Claude Code reports it.
fn claude_limits(body: &Value) -> Section {
    let limits = &body["rate_limits"];
    let mut rows: Vec<Row> = limits["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|limit| {
            let used = limit["percent"].as_f64()?;
            let window = match limit["group"].as_str().or(limit["kind"].as_str()).unwrap_or_default() {
                "weekly" => "This week".to_string(),
                "session" | "five_hour" => "5-hour window".to_string(),
                "daily" => "Today".to_string(),
                "monthly" => "This month".to_string(),
                other => words(other),
            };
            // A limit of its own for one model: "This week · Opus".
            let label = match limit["scope"]["model"]["display_name"].as_str().filter(|model| !model.is_empty()) {
                Some(model) => format!("{window} · {model}"),
                None => window,
            };
            Some(Row::used(label, used, limit["resets_at"].as_str().and_then(epoch_ms)))
        })
        .collect();
    if rows.is_empty() {
        rows.push(Row::said(if body["rate_limits_available"] == false {
            "This sign-in has no plan limits: it pays for what it uses."
        } else {
            "Claude Code reported no limits just now."
        }));
    }
    let extra = &limits["extra_usage"];
    if extra["is_enabled"] == true {
        let unit = 10f64.powi(extra["decimal_places"].as_i64().unwrap_or(2) as i32);
        let amount = |key: &str| extra[key].as_f64().map(|minor| minor / unit);
        if let (Some(used), Some(most)) = (amount("used_credits"), amount("monthly_limit")) {
            rows.push(Row::new("Extra usage this month", format!("${used:.2} of ${most:.2}")));
        }
    }
    Section { title: "Plan limits".into(), rows }
}

/// Who is signed in to Codex and what the thread runs on.
fn codex_status(account: &Value, thread: Option<&Thread>, version: Option<String>) -> Vec<Section> {
    let who = &account["account"];
    let mut rows = Vec::new();
    if let Some(version) = version {
        rows.push(Row::new("Version", version));
    }
    if let Some(email) = who["email"].as_str().filter(|email| !email.is_empty()) {
        rows.push(Row::new("Account", email));
    }
    match who["planType"].as_str().filter(|plan| !plan.is_empty()) {
        Some(plan) => rows.push(Row::new("Plan", words(plan))),
        None if who["type"] == "apiKey" => rows.push(Row::new("Signed in with", "an API key")),
        None => {}
    }
    if let Some(session) = thread.and_then(|thread| thread.session_id.as_deref()) {
        rows.push(Row::new("Session ID", session));
    }
    if let Some(model) = thread.and_then(|thread| thread.model.as_deref()) {
        rows.push(Row::new("Model", model));
    }
    let mut sections = Vec::new();
    if !rows.is_empty() {
        sections.push(Section { title: "Codex".into(), rows });
    }
    if let Some(thread) = thread {
        sections.push(Section { title: "Context".into(), rows: vec![context_row(thread.tokens.as_ref(), NO_COUNT)] });
    }
    sections
}

/// What Codex has not said yet about a thread from before Ruddy kept its count.
const NO_COUNT: &str = "Codex says what a thread has used after each reply. This one has had none since Ruddy began keeping count.";

/// How much of what the model takes the conversation fills, as the agent last said. `none`
/// is what to say of a thread it has said nothing about yet.
fn context_row(count: Option<&Tokens>, none: &str) -> Row {
    if count.is_some_and(|count| count.context == 0 && count.window.is_some()) {
        return Row::said(COMPACTED);
    }
    match count.filter(|count| count.context > 0) {
        Some(count) => match count.window.filter(|window| *window > 0) {
            Some(window) => Row {
                label: Some("In use".into()),
                value: format!("{} of {} tokens", tokens(count.context), tokens(window)),
                percent: Some(percent(count.context, window)),
                resets_at: None,
            },
            None => Row::new("In use", format!("{} tokens", tokens(count.context))),
        },
        None => Row::said(none),
    }
}

/// What to say between a compaction and the next reply, which counts again.
const COMPACTED: &str = "The conversation was compacted. How full it is now comes with the next reply.";

/// What Pi has not said yet about a thread.
const PI_NO_COUNT: &str = "Pi says how full the context is with each reply. This thread has had none since Ruddy began keeping count.";

/// What Pi is, the providers it runs on, and where the thread stands.
fn pi_status(about: &agents::AgentStatus, thread: Option<&Thread>) -> Vec<Section> {
    let mut rows = Vec::new();
    if let Some(version) = &about.version {
        rows.push(Row::new("Version", version.clone()));
    }
    match (about.signed_in, &about.plan) {
        (Some(true), Some(with)) => rows.push(Row::new("Signed in with", with.clone())),
        (Some(false), _) => rows.push(Row::new("Signed in", "No. Add a provider under Settings › Pi.")),
        _ => {}
    }
    if let Some(session) = thread.and_then(|thread| thread.session_id.as_deref()) {
        rows.push(Row::new("Session ID", session));
    }
    if let Some(model) = thread.and_then(|thread| thread.model.as_deref()) {
        rows.push(Row::new("Model", model));
    }
    let mut sections = Vec::new();
    if !rows.is_empty() {
        sections.push(Section { title: pi::NAME.into(), rows });
    }
    if let Some(thread) = thread {
        sections.push(Section { title: "Context".into(), rows: vec![context_row(thread.tokens.as_ref(), PI_NO_COUNT)] });
    }
    sections
}

/// What a Pi thread has used. Pi runs on the user's own providers and knows no limits of theirs.
fn pi_usage(thread: Option<&Thread>) -> Vec<Section> {
    let Some(thread) = thread else {
        return vec![Section { title: pi::NAME.into(), rows: vec![Row::said(PI_NO_LIMITS)] }];
    };
    let row = match thread.tokens.as_ref().filter(|count| count.input + count.output > 0) {
        Some(count) => spent(count),
        None => Row::said(PI_NOTHING_USED),
    };
    vec![Section { title: "This thread".into(), rows: vec![row] }]
}

const PI_NO_LIMITS: &str = "Pi reports no plan limits. Open a thread to see what it has used.";
const PI_NOTHING_USED: &str = "Pi says what a thread has used after each reply. This one has had none since Ruddy began keeping count.";

/// What DeepSeek Harness has not said yet about a thread.
const DSH_NO_COUNT: &str = "DeepSeek Harness says how full the context is after each reply. This thread has had none since Ruddy began keeping count.";

const AGY_NO_COUNT: &str = "Antigravity says how full the context is during each turn. This thread has had none since Ruddy began keeping count.";

/// What Antigravity is, the plan it is signed in with, and where the thread stands.
fn agy_status(about: &agents::AgentStatus, thread: Option<&Thread>) -> Vec<Section> {
    let mut rows = Vec::new();
    if let Some(version) = &about.version {
        rows.push(Row::new("Version", version.clone()));
    }
    match (about.signed_in, &about.plan) {
        (Some(true), Some(plan)) => rows.push(Row::new("Plan", plan.clone())),
        (Some(false), _) => rows.push(Row::new("Signed in", "No. Sign in under Settings › Antigravity.")),
        _ => {}
    }
    if let Some(session) = thread.and_then(|thread| thread.session_id.as_deref()) {
        rows.push(Row::new("Session ID", session));
    }
    let mut sections = Vec::new();
    if !rows.is_empty() {
        sections.push(Section { title: agy::NAME.into(), rows });
    }
    if let Some(thread) = thread {
        sections.push(Section { title: "Context".into(), rows: vec![context_row(thread.tokens.as_ref(), AGY_NO_COUNT)] });
    }
    sections
}

/// What an Antigravity thread has used, or how full it is where that was not said, and how much
/// of the plan is used, by family of models, as `agy usage` says.
fn agy_usage(quotas: &[agy::Quota], thread: Option<&Thread>) -> Vec<Section> {
    let mut sections = Vec::new();
    if let Some(thread) = thread {
        let row = match thread.tokens.as_ref().filter(|count| count.input + count.output > 0) {
            Some(count) => spent(count),
            None => context_row(thread.tokens.as_ref(), AGY_NO_COUNT),
        };
        sections.push(Section { title: "This thread".into(), rows: vec![row] });
    }
    let mut rows = Vec::new();
    for quota in quotas {
        if let Some(left) = quota.hours {
            rows.push(Row::used(format!("{} · 5-hour window", quota.name), f64::from(100 - left.min(100)), quota.hours_resets_at));
        }
        if let Some(left) = quota.week {
            rows.push(Row::used(format!("{} · This week", quota.name), f64::from(100 - left.min(100)), quota.week_resets_at));
        }
    }
    sections.push(Section { title: "Plan limits".into(), rows });
    sections
}

const GROK_NO_COUNT: &str = "Grok Build says how full the context is after each turn. This thread has had none since Ruddy began keeping count.";

/// What Grok Build is, the plan it is signed in with, its MCP servers, and where the thread stands.
fn grok_status(about: &agents::AgentStatus, servers: &[McpServer], thread: Option<&Thread>) -> Vec<Section> {
    let mut rows = Vec::new();
    if let Some(version) = &about.version {
        rows.push(Row::new("Version", version.clone()));
    }
    match (about.signed_in, &about.plan) {
        (Some(true), Some(plan)) if plan == grok::BY_KEY => rows.push(Row::new("Signed in with", "an API key")),
        (Some(true), Some(plan)) => rows.push(Row::new("Plan", plan.clone())),
        (Some(false), _) => rows.push(Row::new("Signed in", "No. Sign in under Settings › Grok Build.")),
        _ => {}
    }
    if let Some(session) = thread.and_then(|thread| thread.session_id.as_deref()) {
        rows.push(Row::new("Session ID", session));
    }
    if let Some(model) = thread.and_then(|thread| thread.model.as_deref()) {
        rows.push(Row::new("Model", model));
    }
    rows.extend(mcp_summary(servers));
    let mut sections = Vec::new();
    if !rows.is_empty() {
        sections.push(Section { title: grok::NAME.into(), rows });
    }
    if let Some(thread) = thread {
        sections.push(Section { title: "Context".into(), rows: vec![context_row(thread.tokens.as_ref(), GROK_NO_COUNT)] });
    }
    sections
}

/// How full a Grok thread is, and how much of the plan is used, as `grok usage` says.
fn grok_usage(said: &grok::Usage, thread: Option<&Thread>) -> Vec<Section> {
    let mut sections = Vec::new();
    if let Some(thread) = thread {
        sections.push(Section { title: "This thread".into(), rows: vec![context_row(thread.tokens.as_ref(), GROK_NO_COUNT)] });
    }
    let mut rows = Vec::new();
    if let Some(plan) = &said.plan {
        rows.push(Row::new("Plan", words(plan)));
    }
    if let Some(used) = said.used {
        rows.push(Row::used("This period".into(), used, said.resets_at));
    }
    if let Some(mode) = &said.beyond {
        rows.push(Row::new("Past the plan", if mode == "disabled" { "Off".to_string() } else { words(mode) }));
    }
    sections.push(Section { title: "Plan limits".into(), rows });
    sections
}

/// What the harness is, who is signed in to it, and where the thread stands: its session, how
/// full the context is, and the goal it has.
fn dsh_status(about: &agents::AgentStatus, thread: Option<&Thread>) -> Vec<Section> {
    let mut rows = Vec::new();
    if let Some(version) = &about.version {
        rows.push(Row::new("Version", version.clone()));
    }
    match (about.signed_in, &about.plan) {
        (Some(true), Some(with)) => {
            let article = if with.starts_with(['A', 'E', 'I', 'O', 'U']) { "an" } else { "a" };
            rows.push(Row::new("Signed in with", format!("{article} {with}")));
        }
        (Some(false), _) => rows.push(Row::new("Signed in", "No. Open DeepSeek Harness to sign in.")),
        _ => {}
    }
    if let Some(session) = thread.and_then(|thread| thread.session_id.as_deref()) {
        rows.push(Row::new("Session ID", session));
    }
    if let Some(goal) = thread.and_then(|thread| thread.goal.as_ref()) {
        let state = match goal.state {
            GoalState::Active => "Working towards it",
            GoalState::Paused => "Paused",
            GoalState::Met => "Met",
            GoalState::Stuck => "Stopped",
        };
        rows.push(Row::new("Goal", format!("{state}: {}", goal.text)));
    }
    let mut sections = Vec::new();
    if !rows.is_empty() {
        sections.push(Section { title: dsh::NAME.into(), rows });
    }
    if let Some(thread) = thread {
        sections.push(Section { title: "Context".into(), rows: vec![context_row(thread.tokens.as_ref(), DSH_NO_COUNT)] });
    }
    sections
}

/// What a limit's window is called, from how long it is.
pub(crate) fn window_name(minutes: Option<u64>) -> String {
    match minutes {
        Some(300) => "5-hour window".into(),
        Some(1440) => "Today".into(),
        Some(10080) => "This week".into(),
        Some(long) if long % 1440 == 0 => format!("{}-day window", long / 1440),
        Some(long) if long % 60 == 0 => format!("{}-hour window", long / 60),
        Some(long) => format!("{long}-minute window"),
        None => "Limit".into(),
    }
}

/// What a thread has read and written, as its agent counted.
fn spent(count: &Tokens) -> Row {
    let cached = if count.cached > 0 { format!(" ({} from the cache)", tokens(count.cached)) } else { String::new() };
    Row::new("Tokens", format!("{} read{cached} · {} written", tokens(count.input), tokens(count.output)))
}

/// What a Codex thread has used, and how much of the plan is.
fn codex_usage(limits: &Value, thread: Option<&Thread>) -> Vec<Section> {
    let mut sections = Vec::new();
    if let Some(thread) = thread {
        let row = match &thread.tokens {
            Some(count) => spent(count),
            None => Row::said(NO_COUNT),
        };
        sections.push(Section { title: "This thread".into(), rows: vec![row] });
    }
    let plan = &limits["rateLimits"];
    let mut rows: Vec<Row> = ["primary", "secondary"]
        .iter()
        .filter_map(|which| {
            let window = &plan[*which];
            let used = window["usedPercent"].as_f64()?;
            Some(Row::used(window_name(window["windowDurationMins"].as_u64()), used, window["resetsAt"].as_u64().map(|secs| secs * 1000)))
        })
        .collect();
    let credits = &plan["credits"];
    if credits["unlimited"] == true {
        rows.push(Row::new("Credits", "Unlimited"));
    } else if credits["hasCredits"] == true {
        if let Some(balance) = credits["balance"].as_str().and_then(|balance| balance.parse::<f64>().ok()) {
            rows.push(Row::new("Credits", grouped(balance.max(0.0).round() as u64)));
        }
    }
    if rows.is_empty() {
        rows.push(Row::said("Codex reported no limits for this sign-in."));
    }
    sections.push(Section { title: "Plan limits".into(), rows });
    sections
}

/// How an MCP server stands, as its agent says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum McpState {
    /// Set up and switched on. Whether it connects the agent did not say.
    On,
    Connected,
    Connecting,
    SignIn,
    Failed,
    Off,
    /// A word Ruddy does not know, as the agent wrote it.
    Other(String),
}

impl McpState {
    fn words(&self) -> String {
        match self {
            Self::On => "On".into(),
            Self::Connected => "Connected".into(),
            Self::Connecting => "Connecting".into(),
            Self::SignIn => "Needs sign-in".into(),
            Self::Failed => "Failed".into(),
            Self::Off => "Off".into(),
            Self::Other(word) => words(word),
        }
    }
}

/// An MCP server an agent is set up with. Its command, its address and its settings are not kept:
/// they can hold a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct McpServer {
    pub name: String,
    pub state: McpState,
    /// How many tools it has, where the agent says.
    pub tools: Option<usize>,
    /// Why it does not work, in the agent's words.
    pub why: Option<String>,
}

/// The most of a server's own words about a failure that a row shows.
const WHY: usize = 200;

/// The most of what an agent says of its settings, or of why it could not answer.
const SAID: usize = 400;

/// Stands where a key, a token or a value was.
const HIDDEN: &str = "[hidden]";

/// How keys that are known by their first letters begin.
const KEY_STARTS: [&str; 22] = [
    "sk-", "sk_", "pk-", "pk_", "rk-", "rk_", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "xapp-", "npm_", "ntn_", "AKIA", "AIza", "ya29",
    "eyJ",
];

/// The first line of an agent's words about an MCP server or its settings, without what could be
/// a secret: addresses, keys and tokens, the values of settings, and pieces of a broken file. The
/// card shows it, and Copy takes it along.
pub(crate) fn safe_words(said: &str, most: usize) -> String {
    // A complaint about broken JSON quotes the file, over many lines and with its quotes unclosed:
    // only the file's name and that it is broken are kept.
    let quotes = said.char_indices().any(|(at, c)| matches!(c, '"' | '`' | '{') || c == '\'' && !said[..at].ends_with(char::is_alphanumeric));
    let about = said.to_lowercase().replace(".json", "");
    if quotes && ["json", "unexpected token", "unexpected identifier"].iter().any(|word| about.contains(word)) {
        let file = said.find(".json").map(|at| &said[..at + ".json".len()]).filter(|file| !file.contains(['"', '`', '{', '\n']));
        return match file {
            Some(file) => format!("{}: Invalid JSON", hide_secrets(file)),
            None => "Invalid JSON".into(),
        };
    }
    let line = runner::first_line(said, usize::MAX);
    // Any other piece of a file is cut off where it begins.
    let piece = line.char_indices().map(|(at, _)| at).find(|&at| {
        let rest = &line[at..];
        let opens = rest.strip_prefix(['{', '[']).is_some_and(|rest| rest.trim_start().starts_with(['"', '\'']));
        opens || rest.strip_prefix('"').and_then(|rest| rest.split_once('"')).is_some_and(|(_, after)| after.trim_start().starts_with(':'))
    });
    let whole = match piece {
        Some(at) => format!("{} …", line[..at].trim_end()),
        None => line,
    };
    runner::first_line(&hide_secrets(&whole), most)
}

/// A line with its addresses, keys, tokens and settings' values hidden, word by word.
fn hide_secrets(line: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    // The next word is a secret; the words up to this quote are.
    let mut next = false;
    let mut until: Option<char> = None;
    for word in line.split(' ') {
        if let Some(quote) = until {
            if word.contains(quote) {
                until = None;
            }
            continue;
        }
        if word.is_empty() {
            words.push(String::new());
            continue;
        }
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        let plain = bare.to_lowercase();
        let scheme = matches!(plain.as_str(), "bearer" | "basic");
        if std::mem::take(&mut next) {
            // "Authorization: Bearer x", "token = x": the secret is still to come.
            if scheme || matches!(word, "=" | ":") {
                next = true;
                words.push(word.to_string());
                continue;
            }
            // "a Bearer token is needed" gives nothing away.
            if !matches!(plain.as_str(), "token" | "tokens" | "auth" | "authentication" | "authorization") {
                until = word.chars().next().filter(|quote| matches!(quote, '"' | '\'') && !word[1..].contains(*quote));
                words.push(HIDDEN.into());
                continue;
            }
        }
        if let Some(at) = word.find("://") {
            let from = word[..at].rfind(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '-' | '.')).map_or(0, |last| last + word[last..].chars().next().map_or(1, char::len_utf8));
            let ends = &word[word.trim_end_matches(['"', '\'', '`', ')', ']', '>', ',', '.', ';', ':']).len()..];
            words.push(format!("{}[address]{ends}", hide_value(&word[..from])));
            continue;
        }
        if let Some((name, value)) = word.split_once('=').filter(|(name, value)| !name.is_empty() && !value.is_empty()) {
            until = value.chars().next().filter(|quote| matches!(quote, '"' | '\'') && !value[1..].contains(*quote));
            // An address without its scheme: what is asked of it goes too.
            words.push(format!("{}{HIDDEN}", name.split_once('?').map_or(format!("{name}="), |(place, _)| format!("{place}?"))));
            continue;
        }
        let names = names_a_secret(&plain) || plain == "key" && words.last().is_some_and(|before| matches!(before.to_lowercase().as_str(), "api" | "access" | "secret"));
        next = scheme || names && (word.ends_with([':', '=']) || word.starts_with("--"));
        // "token = x", with the sign on its own.
        if matches!(word, "=" | ":") && words.last().is_some_and(|before| names_a_secret(&before.to_lowercase())) {
            next = true;
        }
        words.push(if word.contains('@') && word.split('@').next().is_some_and(|who| who.contains(':')) { HIDDEN.into() } else { hide_keys(word) });
    }
    words.join(" ")
}

/// What comes before an address in its word: `URL=` keeps its name, and a value goes.
fn hide_value(before: &str) -> String {
    before.split_once('=').map_or(before.to_string(), |(name, _)| format!("{name}="))
}

/// Whether a word is the name of a secret: `token`, `API_KEY`, `x-api-key`, `Authorization`.
fn names_a_secret(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    ["token", "secret", "password", "passwd", "authorization", "credentials", "apikey", "_key", "-key"].iter().any(|name| word.ends_with(name))
}

/// A word with the parts of it that are keys hidden.
fn hide_keys(word: &str) -> String {
    word.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
        .map(|part| {
            let key = part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'));
            if is_key(key) { format!("{HIDDEN}{}", &part[key.len()..]) } else { part.to_string() }
        })
        .collect()
}

/// Whether a run of letters and digits is a key: by how it begins, or long and mixed as no word is.
fn is_key(part: &str) -> bool {
    let mixed = |run: &str| run.chars().any(|c| c.is_ascii_digit()) && run.chars().any(|c| c.is_ascii_alphabetic());
    let uuid = part.len() == 36 && part.split('-').map(str::len).eq([8, 4, 4, 4, 12]);
    uuid || part.len() >= 8 && KEY_STARTS.iter().any(|start| part.starts_with(start)) || part.split(['-', '_']).any(|run| run.len() >= 20 && mixed(run))
}

/// A server as a row: "Connected · 43 tools", "Failed: spawn npx ENOENT".
fn mcp_row(server: &McpServer) -> Row {
    let mut value = server.state.words();
    match (&server.state, server.tools, &server.why) {
        (McpState::Failed | McpState::Other(_), _, Some(why)) => value = format!("{value}: {}", safe_words(why, WHY)),
        (McpState::On | McpState::Connected, Some(tools), _) => {
            value = match tools {
                0 => format!("{value} · no tools"),
                1 => format!("{value} · 1 tool"),
                many => format!("{value} · {} tools", grouped(many as u64)),
            }
        }
        _ => {}
    }
    Row::new(&server.name, value)
}

/// An agent's MCP servers, or that it has none.
fn mcp_section(agent: &str, servers: &[McpServer]) -> Section {
    let rows = if servers.is_empty() { vec![Row::said(&format!("No MCP servers are set up for {agent}."))] } else { servers.iter().map(mcp_row).collect() };
    Section { title: agent.into(), rows }
}

/// All of an agent's MCP servers in one row, for Status: "5 on, 1 failed". None where it has none.
fn mcp_summary(servers: &[McpServer]) -> Option<Row> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for server in servers {
        let state = server.state.words().to_lowercase();
        match counts.iter_mut().find(|(known, _)| *known == state) {
            Some((_, count)) => *count += 1,
            None => counts.push((state, 1)),
        }
    }
    let said: Vec<String> = counts.into_iter().map(|(state, count)| format!("{count} {state}")).collect();
    (!said.is_empty()).then(|| Row::new("MCP servers", said.join(", ")))
}

/// Codex's Status with its MCP servers in a row of its own, after what else Codex is.
fn with_mcp(mut sections: Vec<Section>, servers: &[McpServer]) -> Vec<Section> {
    if let Some(row) = mcp_summary(servers) {
        match sections.iter_mut().find(|section| section.title == "Codex") {
            Some(codex) => codex.rows.push(row),
            None => sections.insert(0, Section { title: "Codex".into(), rows: vec![row] }),
        }
    }
    sections
}

/// Reads Claude Code's answer to `mcp_status`. None if it is not one.
fn claude_mcp(body: &Value) -> Option<Vec<McpServer>> {
    let servers = body["mcpServers"].as_array()?.iter().filter_map(|server| {
        let state = match server["status"].as_str().unwrap_or_default() {
            "connected" => McpState::Connected,
            "pending" => McpState::Connecting,
            "needs-auth" => McpState::SignIn,
            "failed" => McpState::Failed,
            "disabled" => McpState::Off,
            "" => McpState::On,
            other => McpState::Other(other.to_string()),
        };
        Some(McpServer {
            name: server["name"].as_str()?.to_string(),
            state,
            tools: server["tools"].as_array().map(Vec::len),
            why: server["error"].as_str().map(str::to_string),
        })
    });
    Some(servers.collect())
}

/// Whether Claude Code is still connecting: a server is on its way, or claude.ai's own are not listed yet.
fn claude_mcp_settling(body: &Value) -> bool {
    body["connectorsPending"] == true || body["mcpServers"].as_array().is_some_and(|servers| servers.iter().any(|server| server["status"] == "pending"))
}

/// What a Claude Code that does not know `mcp_status` says of its servers on its status screen:
/// all of them in one row.
fn claude_mcp_said(status: &Value) -> Section {
    let rows: Vec<Row> = claude_status(status).into_iter().flat_map(|section| section.rows).filter(|row| row.label.as_deref() == Some("MCP servers")).collect();
    if rows.is_empty() {
        return mcp_section("Claude Code", &[]);
    }
    Section { title: "Claude Code".into(), rows }
}

/// How long Claude Code's servers are given to connect before they are shown as they are.
const MCP_SETTLES_WITHIN: Duration = Duration::from_secs(8);
const MCP_ASKED_EVERY: Duration = Duration::from_millis(300);

/// Asks a Claude Code started for it how the servers of the project in `cwd` stand. It connects to
/// them as it starts, and says "pending" of each until then, so it is asked again until they have
/// settled. It is given no message, and no model is called.
fn claude_mcp_settled(cwd: &str) -> Result<Value, String> {
    let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
    let mut child = crate::sys::command(bin)
        .current_dir(cwd)
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Claude Code: {err}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Could not connect to Claude Code.".into());
    };
    let said = settled_over(stdin, stdout, Duration::from_secs(20), MCP_SETTLES_WITHIN);
    // With its input closed it ends its servers and goes by itself. The card does not wait for that.
    thread::spawn(move || {
        let leaves_by = Instant::now() + Duration::from_secs(3);
        while Instant::now() < leaves_by && matches!(child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(40));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    said
}

/// Asks for `mcp_status` until nothing is on its way any more, or `settles` has passed. The last
/// answer is given, and an error only if there was none within `patience`.
fn settled_over(mut input: impl Write, output: impl std::io::Read + Send + 'static, patience: Duration, settles: Duration) -> Result<Value, String> {
    let (found, answers) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            if event["type"] == "control_response" && found.send(event["response"].clone()).is_err() {
                break;
            }
        }
    });
    let begun = Instant::now();
    let mut last = None;
    loop {
        let asked = json!({ "type": "control_request", "request_id": "mcp", "request": { "subtype": "mcp_status" } });
        let answer = match writeln!(input, "{asked}").and_then(|()| input.flush()) {
            Ok(()) => answers.recv_timeout(patience.saturating_sub(begun.elapsed())).ok(),
            Err(_) => None,
        };
        let Some(answer) = answer else { return last.ok_or_else(|| "Claude Code did not answer.".into()) };
        if answer["subtype"] != "success" {
            return last.ok_or_else(|| answer["error"].as_str().unwrap_or("Claude Code could not answer.").to_string());
        }
        let body = answer["response"].clone();
        if !claude_mcp_settling(&body) || begun.elapsed() >= settles {
            return Ok(body);
        }
        last = Some(body);
        thread::sleep(MCP_ASKED_EVERY);
    }
}

/// An agent's MCP servers, for the MCP card.
fn mcp_of<R: Runtime>(app: &AppHandle<R>, agent: &str, thread: Option<&Thread>, cwd: &str, model: Option<&str>) -> Result<Vec<Section>, String> {
    let sections = match agent {
        "claude" => {
            let session = thread.and_then(|thread| thread.session_id.as_deref());
            let model = thread.and_then(|thread| thread.model.as_deref()).or(model);
            let ask = |subtype: &str| {
                let asked = [json!({ "subtype": subtype })];
                runner::ask(app, thread.map(|thread| thread.id.as_str()), cwd, session, model, &asked).pop().unwrap_or_else(|| Err("Claude Code did not answer.".into()))
            };
            // A run at work has its servers connected, Ruddy's own among them, and is asked itself.
            let said = if thread.is_some_and(at_work) { ask("mcp_status") } else { claude_mcp_settled(cwd) };
            match said.ok().as_ref().and_then(claude_mcp) {
                Some(servers) => vec![mcp_section("Claude Code", &servers)],
                None => vec![claude_mcp_said(&ask("get_status")?)],
            }
        }
        "codex" => vec![mcp_section("Codex", &codex::mcp_servers(cwd, Duration::from_secs(20))?)],
        agy::ID => vec![mcp_section(agy::NAME, &agy::mcp_servers(cwd)?)],
        grok::ID => vec![mcp_section(grok::NAME, &grok::mcp_servers(cwd)?)],
        pi::ID => pi_mcp(&pi::mcp_servers(cwd)?),
        // The harness has no way to say. The window does not offer the card there.
        _ => vec![Section { title: "MCP".into(), rows: vec![Row::said("This agent does not say which MCP servers it has.")] }],
    };
    Ok(sections)
}

/// Pi's servers, and what it says of the files they are set up in. With a file it could not read
/// and no server, that is all there is to say.
fn pi_mcp((servers, said): &(Vec<McpServer>, Vec<String>)) -> Vec<Section> {
    let mut section = mcp_section(pi::NAME, servers);
    if servers.is_empty() && !said.is_empty() {
        section.rows.clear();
    }
    section.rows.extend(said.iter().map(|said| Row::said(&safe_words(said, SAID))));
    vec![section]
}

/// What the agent says of itself and of a thread: `status` (who is signed in, the session, how
/// full the context is), `usage` (what the thread has used, and how much of the plan is) or
/// `mcp` (its MCP servers and how each stands).
/// At a project's home there is no thread, and the agent picked there is asked.
#[tauri::command(async)]
pub fn report<R: Runtime>(
    app: AppHandle<R>,
    kind: String,
    project_id: String,
    agent: Option<String>,
    thread_id: Option<String>,
    model: Option<String>,
) -> Result<Report, String> {
    let usage = match kind.as_str() {
        "status" | "context" | "mcp" => false,
        "usage" => true,
        _ => return Err("Ruddy does not know that.".into()),
    };
    let (thread, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let cwd = store.data.projects.iter().find(|p| p.id == project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        let thread = match &thread_id {
            Some(id) => Some(store.data.threads.iter().find(|t| &t.id == id && t.project_id == project_id).cloned().ok_or("That thread is no longer there.")?),
            None => None,
        };
        (thread, cwd)
    };
    if kind == "context" {
        return context_of(&app, thread.as_ref(), &cwd);
    }
    let agent = thread.as_ref().map(|thread| thread.agent.clone()).or(agent).unwrap_or_else(|| "claude".into());
    if kind == "mcp" {
        return Ok(Report { sections: mcp_of(&app, &agent, thread.as_ref(), &cwd, model.as_deref()).map_err(|why| safe_words(&why, SAID))?, ..Default::default() });
    }
    let unanswered = || Err("Claude Code did not answer.".to_string());
    let sections = match agent.as_str() {
        "claude" => {
            let id = thread.as_ref().map(|thread| thread.id.as_str());
            let session = thread.as_ref().and_then(|thread| thread.session_id.as_deref());
            let model = thread.as_ref().and_then(|thread| thread.model.as_deref()).or(model.as_deref());
            if usage {
                let asked = [json!({ "subtype": "get_usage", "skip_behaviors": true })];
                let said = runner::ask(&app, id, &cwd, session, model, &asked).pop().unwrap_or_else(unanswered)?;
                let mut sections = Vec::new();
                if session.is_some() {
                    sections.push(claude_spent(&said["session"]));
                }
                sections.push(claude_limits(&said));
                sections
            } else {
                let asked = [json!({ "subtype": "get_status" }), json!({ "subtype": "get_context_usage" })];
                let mut said = runner::ask(&app, id, &cwd, session, model, &asked).into_iter();
                let status = said.next().unwrap_or_else(unanswered)?;
                // Without the context the rest is shown all the same. With it, the thread's count is brought up to date.
                let context = said.next().and_then(Result::ok);
                if let (Some(id), Some(count)) = (id, context.as_ref().and_then(context::from_claude_report)) {
                    update_thread(&app, id, false, |thread| context::keep(thread, &count));
                }
                claude_status(&status).into_iter().chain(context.as_ref().and_then(claude_context)).collect()
            }
        }
        "codex" => {
            // Status names the MCP servers too, asked meanwhile. Without them the rest is shown all the same.
            let folder = cwd.clone();
            let servers = (!usage).then(|| thread::spawn(move || codex::mcp_servers(&folder, MCP_SETTLES_WITHIN)));
            let (account, limits) = codex::account(&cwd)?;
            if usage {
                codex_usage(&limits, thread.as_ref())
            } else {
                let servers = servers.and_then(|asked| asked.join().ok()).and_then(Result::ok).unwrap_or_default();
                let version = agents::find_bin("codex").and_then(|bin| agents::version(&bin));
                with_mcp(codex_status(&account, thread.as_ref(), version), &servers)
            }
        }
        agy::ID if usage => agy_usage(&agy::agy_usage()?, thread.as_ref()),
        agy::ID => agy_status(&agy::status(), thread.as_ref()),
        // Someone on an API key has no plan to ask about: how full the thread is says what there is.
        grok::ID if usage => match grok::usage() {
            Ok(said) => grok_usage(&said, thread.as_ref()),
            Err(why) => match (&thread, grok::status().plan.as_deref()) {
                (Some(_), Some(grok::BY_KEY)) => grok_usage(&grok::Usage::default(), thread.as_ref()).into_iter().filter(|section| !section.rows.is_empty()).collect(),
                _ => return Err(why),
            },
        },
        grok::ID => {
            // Status names the MCP servers too, asked meanwhile. Without them the rest is shown all the same.
            let folder = cwd.clone();
            let servers = thread::spawn(move || grok::mcp_servers(&folder));
            let about = grok::status();
            grok_status(&about, &servers.join().ok().and_then(Result::ok).unwrap_or_default(), thread.as_ref())
        }
        // The harness has no plan limits to ask for: only Status says something of it.
        dsh::ID if !usage => dsh_status(&dsh::status(), thread.as_ref()),
        pi::ID if usage => pi_usage(thread.as_ref()),
        pi::ID => pi_status(&pi::status(), thread.as_ref()),
        // The other agents have nothing to ask yet: the window shows what Ruddy knows.
        _ => Vec::new(),
    };
    Ok(Report { sections, ..Default::default() })
}

/// How full a thread's context is, for the Context card. Claude Code is asked what fills it,
/// which costs nothing and brings the thread's count up to date; another agent's last count is shown.
fn context_of<R: Runtime>(app: &AppHandle<R>, thread: Option<&Thread>, cwd: &str) -> Result<Report, String> {
    let Some(thread) = thread else { return Ok(Report::default()) };
    if let (true, Some(session)) = (thread.agent == "claude", thread.session_id.as_deref()) {
        let asked = [json!({ "subtype": "get_context_usage" })];
        let said = runner::ask(app, Some(&thread.id), cwd, Some(session), thread.model.as_deref(), &asked)
            .pop()
            .unwrap_or_else(|| Err("Claude Code did not answer.".into()))?;
        if let Some(count) = context::from_claude_report(&said) {
            update_thread(app, &thread.id, false, |thread| context::keep(thread, &count));
            let source = said["autocompactSource"].as_str().map(str::to_string);
            let figures = context::Figures { parts: context::claude_parts(&said), source, ..context::Figures::of(&count) };
            return Ok(Report { context: Some(figures), ..Default::default() });
        }
    }
    // Antigravity names the model's whole window as it works; the card shows where it compacts in it.
    if thread.agent == agy::ID {
        let saved = app.state::<AppState>().store.lock().unwrap().data.agy_auto_compact.clone();
        if let Some(figures) = agy_figures(thread, &saved, context::agy_env_override().as_deref()) {
            return Ok(Report { context: Some(figures), ..Default::default() });
        }
    }
    // Codex, Grok Build and Pi: where each compacts in the model's window, and the points the card offers.
    if thread.agent == grok::ID {
        let saved = app.state::<AppState>().store.lock().unwrap().data.grok_auto_compact.clone();
        let used = thread.tokens.as_ref().map(|count| count.context);
        let filled = thread.session_id.as_deref().and_then(|session| grok::context_now(&thread.id, cwd, session, used)).unwrap_or_default();
        if let Some(figures) = grok_context(thread, &filled, &saved, context::grok_config_percent(thread.model.as_deref())) {
            return Ok(Report { context: Some(figures), ..Default::default() });
        }
    }
    if thread.agent == "codex" {
        let saved = app.state::<AppState>().store.lock().unwrap().data.codex_auto_compact.clone();
        if let Some(figures) = context::codex_figures(thread, &saved, context::codex_config_compact_limit()) {
            return Ok(Report { context: Some(figures), ..Default::default() });
        }
    }
    if thread.agent == "pi" {
        if let Some(figures) = context::pi_figures(thread, cwd, crate::pi::home().as_deref()) {
            return Ok(Report { context: Some(figures), ..Default::default() });
        }
    }
    Ok(Report { context: thread.tokens.as_ref().map(context::Figures::of), ..Default::default() })
}

/// How full a Grok thread is and what fills it, where Grok said so (`filled`), and where it compacts.
fn grok_context(thread: &Thread, filled: &Value, saved: &BTreeMap<String, u64>, percent: Option<u64>) -> Option<context::Figures> {
    let tokens = context::grok_counted(thread.tokens.clone(), filled).or_else(|| thread.tokens.clone());
    let figures = context::grok_figures(&Thread { tokens, ..thread.clone() }, saved, percent)?;
    Some(context::Figures { parts: context::grok_parts(filled), ..figures })
}

/// Whether the thread is at work, or waits on the user: where it compacts waits for its turn to end.
fn at_work(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting)
}

/// A point the user picked on the Context card for Codex to compact at, checked against the
/// thread. Gives the model the pick is for.
fn codex_pick_for(thread: &Thread, value: Option<u64>) -> Result<String, String> {
    if thread.agent != "codex" {
        return Err("Only a Codex thread takes this point.".into());
    }
    if at_work(thread) {
        return Err("Codex is at work in this thread. Pick a point once its turn is over.".into());
    }
    let model = thread.model.clone().ok_or("Codex has not said which model this thread is on yet.")?;
    let window = thread.tokens.as_ref().and_then(|count| count.window).filter(|window| *window > 0).ok_or("Codex has not said how big this model's window is yet.")?;
    if let Some(value) = value {
        context::codex_pick_ok(value, window, thread.tokens.as_ref().map_or(0, |count| count.context))?;
    }
    Ok(model)
}

/// Has Codex compact at `value` tokens on the thread's model from the next time a thread is
/// opened, or where it does by itself (`None`). Kept per model: the model's other threads that
/// are not at work show it at once.
#[tauri::command]
pub fn set_codex_auto_compact<R: Runtime>(app: AppHandle<R>, thread_id: String, value: Option<u64>) -> Result<context::Figures, String> {
    let limit = context::codex_config_compact_limit();
    let (figures, ids, saved) = {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let model = codex_pick_for(&thread, value)?;
        match value {
            Some(value) => store.data.codex_auto_compact.insert(model.clone(), value),
            None => store.data.codex_auto_compact.remove(&model),
        };
        store.save_index();
        let saved = store.data.codex_auto_compact.clone();
        let figures = context::codex_figures(&thread, &saved, limit).unwrap_or_default();
        let ids: Vec<String> = store
            .data
            .threads
            .iter()
            .filter(|other| other.agent == "codex" && other.model.as_deref() == Some(model.as_str()) && other.tokens.is_some())
            .filter(|other| other.id == thread_id || !at_work(other))
            .map(|other| other.id.clone())
            .collect();
        (figures, ids, saved)
    };
    update_threads(&app, &ids, |thread| {
        if let Some(now) = context::codex_figures(thread, &saved, limit) {
            if let Some(count) = thread.tokens.as_mut() {
                count.compacts_at = now.compacts_at;
            }
        }
    });
    Ok(figures)
}

/// A point the user picked on the Context card for Pi to compact at, checked against the thread
/// and Pi's settings for its project. Gives the model, and what Pi is to keep free on it.
fn pi_pick_for(thread: &Thread, cwd: &str, home: Option<&std::path::Path>, value: Option<u64>) -> Result<(String, Option<u64>), String> {
    if thread.agent != "pi" {
        return Err("Only a Pi thread takes this point.".into());
    }
    if at_work(thread) {
        return Err("Pi is at work in this thread. Pick a point once its turn is over.".into());
    }
    let model = thread.model.clone().ok_or("Pi has not said which model this thread is on yet.")?;
    let window = thread.tokens.as_ref().and_then(|count| count.window).filter(|window| *window > 0).ok_or("Pi has not said how big this model's window is yet.")?;
    match context::pi_reserve_detail(cwd, home, Some(&model)).1 {
        "disabled" => return Err("Pi does not compact by itself here: its settings turn that off.".into()),
        "project" => return Err("This project's own Pi settings say where it compacts.".into()),
        _ => {}
    }
    let reserve = match value {
        Some(value) => {
            context::pi_pick_ok(value, window, thread.tokens.as_ref().map_or(0, |count| count.context))?;
            Some(window - value)
        }
        None => None,
    };
    Ok((model, reserve))
}

/// Has Pi compact at `value` tokens on the thread's model, or where it does by itself (`None`):
/// written into Pi's own settings, as what it keeps free on the model. The model's other
/// threads that are not at work, and whose projects do not say otherwise, show it at once.
#[tauri::command]
pub fn set_pi_auto_compact<R: Runtime>(app: AppHandle<R>, thread_id: String, value: Option<u64>) -> Result<context::Figures, String> {
    let home = crate::pi::home().ok_or("Ruddy could not find Pi's folder.")?;
    let (thread, cwd, others) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let cwd_of = |thread: &Thread| store.data.projects.iter().find(|project| project.id == thread.project_id).map(|project| project.path.clone());
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let cwd = cwd_of(&thread).ok_or("That project is no longer in Ruddy.")?;
        let others: Vec<(String, String)> = store
            .data
            .threads
            .iter()
            .filter(|other| other.agent == "pi" && other.model == thread.model && other.tokens.is_some())
            .filter(|other| other.id == thread_id || !at_work(other))
            .filter_map(|other| Some((other.id.clone(), cwd_of(other)?)))
            .collect();
        (thread, cwd, others)
    };
    let (model, reserve) = pi_pick_for(&thread, &cwd, Some(&home), value)?;
    context::pi_set_model_reserve(&home, &model, reserve)?;
    let figures = context::pi_figures(&thread, &cwd, Some(&home)).unwrap_or_default();
    let places: std::collections::HashMap<String, String> = others.into_iter().collect();
    let ids: Vec<String> = places.keys().cloned().collect();
    update_threads(&app, &ids, |thread| {
        let Some(cwd) = places.get(&thread.id) else { return };
        if let Some(now) = context::pi_figures(thread, cwd, Some(&home)).filter(|now| !matches!(now.source.as_deref(), Some("project" | "disabled"))) {
            if let Some(count) = thread.tokens.as_mut() {
                count.compacts_at = now.compacts_at;
            }
        }
    });
    Ok(figures)
}

/// A point the user picked on the Context card for Grok Build to compact at, checked against the
/// thread. Gives the model the pick is for.
fn grok_pick_for(thread: &Thread, value: Option<u64>) -> Result<String, String> {
    if thread.agent != grok::ID {
        return Err("Only a Grok Build thread takes this point.".into());
    }
    if at_work(thread) {
        return Err("Grok Build is at work in this thread. Pick a point once its turn is over.".into());
    }
    let model = thread.model.clone().ok_or("Grok Build has not said which model this thread is on yet.")?;
    let window = thread.tokens.as_ref().and_then(|count| count.window).filter(|window| *window > 0).ok_or("Grok Build has not said how big this model's window is yet.")?;
    if let Some(value) = value {
        context::grok_pick_ok(value, window, thread.tokens.as_ref().map_or(0, |count| count.context))?;
    }
    Ok(model)
}

/// Has Grok Build compact at `value` tokens on the thread's model from its next turn, or where it
/// does by itself (`None`). Kept per model: the model's other threads that are not at work show it at once.
#[tauri::command]
pub fn set_grok_auto_compact<R: Runtime>(app: AppHandle<R>, thread_id: String, value: Option<u64>) -> Result<context::Figures, String> {
    let (figures, ids, saved, percent) = {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let model = grok_pick_for(&thread, value)?;
        let percent = context::grok_config_percent(Some(&model));
        match value {
            Some(value) => store.data.grok_auto_compact.insert(model.clone(), value),
            None => store.data.grok_auto_compact.remove(&model),
        };
        store.save_index();
        let saved = store.data.grok_auto_compact.clone();
        let figures = context::grok_figures(&thread, &saved, percent).unwrap_or_default();
        let ids: Vec<String> = store
            .data
            .threads
            .iter()
            .filter(|other| other.agent == grok::ID && other.model.as_deref() == Some(model.as_str()) && other.tokens.is_some())
            .filter(|other| other.id == thread_id || !at_work(other))
            .map(|other| other.id.clone())
            .collect();
        (figures, ids, saved, percent)
    };
    update_threads(&app, &ids, |thread| {
        if let Some(now) = context::grok_figures(thread, &saved, percent) {
            if let Some(count) = thread.tokens.as_mut() {
                count.compacts_at = now.compacts_at;
            }
        }
    });
    Ok(figures)
}

/// An Antigravity thread's figures for the Context card, with who chose its window.
fn agy_figures(thread: &Thread, saved: &BTreeMap<String, u64>, env_override: Option<&str>) -> Option<context::Figures> {
    let (count, source) = context::agy_figures(thread, saved, env_override)?;
    Some(context::Figures { source: Some(source.to_string()), ..context::Figures::of(&count) })
}

/// What the user picked on the Context card for where Antigravity compacts, checked against
/// the thread: the model's window, what the thread has in use, and whether it is at work.
/// Gives the model the pick is for, and the model's whole window.
fn agy_pick_for(thread: &Thread, value: Option<u64>) -> Result<String, String> {
    if thread.agent != agy::ID {
        return Err("Only an Antigravity thread takes this window.".into());
    }
    if matches!(thread.status, Status::Working | Status::Waiting) {
        return Err("Antigravity is at work in this thread. Pick a window once its turn is over.".into());
    }
    let model = thread.model.clone().ok_or("Antigravity has not said which model this thread is on yet.")?;
    let raw = context::agy_raw_window(Some(&model), thread.tokens.as_ref().and_then(|count| count.window))
        .filter(|raw| context::agy_default_compacts_at(Some(&model), *raw).is_some())
        .ok_or_else(|| format!("Ruddy does not know where Antigravity compacts on {model}."))?;
    if let Some(value) = value {
        context::agy_pick_ok(value, raw, thread.tokens.as_ref().map_or(0, |count| count.context))?;
    }
    Ok(model)
}

/// Has Antigravity compact at `value` tokens on the thread's model from its next run, or where
/// it does by itself (`None`). Kept per model, as Claude Code keeps `/autocompact`: the model's
/// other threads that are not at work are measured against it at once.
#[tauri::command]
pub fn set_agy_auto_compact<R: Runtime>(app: AppHandle<R>, thread_id: String, value: Option<u64>) -> Result<context::Figures, String> {
    let env_override = context::agy_env_override();
    let (figures, ids, saved) = {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let model = agy_pick_for(&thread, value)?;
        match value {
            Some(value) => store.data.agy_auto_compact.insert(model.clone(), value),
            None => store.data.agy_auto_compact.remove(&model),
        };
        store.save_index();
        let saved = store.data.agy_auto_compact.clone();
        let figures = agy_figures(&thread, &saved, env_override.as_deref()).unwrap_or_default();
        let ids: Vec<String> = store
            .data
            .threads
            .iter()
            .filter(|other| other.agent == agy::ID && other.model.as_deref() == Some(model.as_str()) && other.tokens.is_some())
            .filter(|other| other.id == thread_id || !matches!(other.status, Status::Working | Status::Waiting))
            .map(|other| other.id.clone())
            .collect();
        (figures, ids, saved)
    };
    update_threads(&app, &ids, |thread| {
        if let Some((now, _)) = context::agy_figures(thread, &saved, env_override.as_deref()) {
            if let Some(count) = thread.tokens.as_mut() {
                count.window = now.window;
                count.compacts_at = now.compacts_at;
            }
        }
    });
    Ok(figures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Goal;

    #[test]
    fn the_harness_says_what_it_is_and_where_a_thread_stands() {
        let about = agents::AgentStatus { version: Some("0.2.2-rc.5".into()), signed_in: Some(true), plan: Some("DeepSeek account".into()), ..Default::default() };
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "dsh", "sessionId": "9874f2e8", "model": "deepseek-account/deepseek-v4-pro", "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap();
        // Before the harness has said anything of the thread.
        let sections = dsh_status(&about, Some(&thread));
        assert_eq!(sections[0].title, "DeepSeek Harness");
        let said = |label: &str, value: &str| (label.to_string(), value.to_string());
        assert_eq!(labels(&sections[0]), [said("Version", "0.2.2-rc.5"), said("Signed in with", "a DeepSeek account"), said("Session ID", "9874f2e8")]);
        assert_eq!((sections[1].title.as_str(), sections[1].rows[0].value.as_str()), ("Context", DSH_NO_COUNT));

        // After a reply it has said how full the context is, and the goal is named with where it stands.
        thread.tokens = Some(Tokens { context: 6125, window: Some(1_000_000), ..Default::default() });
        thread.goal = Some(Goal { text: "all tests pass".into(), state: GoalState::Paused, since: 0, tokens: 0, secs: 0, note: None, options: Default::default() });
        let sections = dsh_status(&about, Some(&thread));
        assert_eq!(labels(&sections[0]).last(), Some(&said("Goal", "Paused: all tests pass")));
        let context = &sections[1].rows[0];
        assert_eq!((context.label.as_deref(), context.value.as_str(), context.percent), (Some("In use"), "6.1k of 1m tokens", Some(1)));

        // At a project's home there is no thread to speak of. Signed in with a key, or not at all.
        let with_key = agents::AgentStatus { plan: Some("API key".into()), ..about.clone() };
        let home = dsh_status(&with_key, None);
        assert_eq!(home.len(), 1);
        assert_eq!(labels(&home[0]), [said("Version", "0.2.2-rc.5"), said("Signed in with", "an API key")]);
        let out = agents::AgentStatus { signed_in: Some(false), plan: None, ..about };
        assert_eq!(labels(&dsh_status(&out, None)[0]).last(), Some(&said("Signed in", "No. Open DeepSeek Harness to sign in.")));
    }

    #[test]
    fn pi_says_what_it_is_and_what_a_thread_has_used() {
        let about = agents::AgentStatus { version: Some("1.11.0".into()), signed_in: Some(true), plan: Some("OpenAI Codex".into()), ..Default::default() };
        let said = |label: &str, value: &str| (label.to_string(), value.to_string());
        let count = Tokens { input: 39_896, cached: 32_768, output: 1_200, context: 19_977, window: Some(272_000), compacts_at: None };
        let thread = a_thread_of("pi", "openai-codex/gpt-6.1-sol", "idle", Some(count.clone()));
        let sections = pi_status(&about, Some(&thread));
        assert_eq!((sections.len(), sections[0].title.as_str(), sections[1].title.as_str()), (2, "Pi", "Context"));
        assert_eq!(labels(&sections[0]), [
            said("Version", "1.11.0"),
            said("Signed in with", "OpenAI Codex"),
            said("Session ID", "s"),
            said("Model", "openai-codex/gpt-6.1-sol"),
        ]);
        assert_eq!(labels(&sections[1]), [said("In use", "20k of 272k tokens")]);
        assert_eq!(pi_status(&about, Some(&a_thread_of("pi", "m", "idle", None)))[1].rows, [Row::said(PI_NO_COUNT)]);
        // At a project's home: Pi alone, with no provider yet, or with no word on it.
        let out = agents::AgentStatus { signed_in: Some(false), plan: None, ..about };
        let home = pi_status(&out, None);
        assert_eq!((home.len(), labels(&home[0])), (1, vec![said("Version", "1.11.0"), said("Signed in", "No. Add a provider under Settings › Pi.")]));
        assert!(pi_status(&Default::default(), None).is_empty());

        let used = pi_usage(Some(&thread));
        assert_eq!((used.len(), used[0].title.as_str()), (1, "This thread"));
        assert_eq!(labels(&used[0]), [said("Tokens", "39.9k read (32.8k from the cache) · 1.2k written")]);
        for none in [None, Some(Tokens { input: 0, cached: 0, output: 0, ..count })] {
            assert_eq!(pi_usage(Some(&a_thread_of("pi", "m", "idle", none)))[0].rows, [Row::said(PI_NOTHING_USED)]);
        }
        assert_eq!(pi_usage(None)[0].rows, [Row::said(PI_NO_LIMITS)]);
    }

    #[test]
    fn antigravitys_usage_is_the_thread_and_the_plan() {
        let quotas = [agy::Quota { name: "Gemini models".into(), week: Some(91), week_resets_at: Some(5), hours: Some(70), hours_resets_at: None }];
        let said = |label: &str, value: &str| (label.to_string(), value.to_string());
        let plan = [said("Gemini models · 5-hour window", "30% used"), said("Gemini models · This week", "9% used")];
        // At a project's home: the plan alone.
        let home = agy_usage(&quotas, None);
        assert_eq!((home.len(), home[0].title.as_str(), labels(&home[0])), (1, "Plan limits", plan.to_vec()));
        // In a thread, what it has used comes first; how full it is, where Antigravity said only that.
        let of = |count: Option<Tokens>| agy_usage(&quotas, Some(&an_agy_thread("gemini-4-neon", "idle", count)));
        let used = of(Some(Tokens { input: 12_000, cached: 0, output: 800, context: 11_504, window: Some(512_000), compacts_at: None }));
        assert_eq!((used[0].title.as_str(), labels(&used[0])), ("This thread", vec![said("Tokens", "12k read · 800 written")]));
        assert_eq!((used.len(), labels(&used[1])), (2, plan.to_vec()));
        let full = of(Some(Tokens { context: 11_504, window: Some(512_000), ..Default::default() }));
        assert_eq!((labels(&full[0]), full[0].rows[0].percent), (vec![said("In use", "11.5k of 512k tokens")], Some(2)));
        assert_eq!(of(None)[0].rows, [Row::said(AGY_NO_COUNT)]);
    }

    fn an_agy_thread(model: &str, status: &str, tokens: Option<Tokens>) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "a", "projectId": "p", "title": "t", "agent": "agy", "sessionId": "s", "model": model, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": status, "items": [],
        }))
        .unwrap();
        thread.tokens = tokens;
        thread
    }

    #[test]
    fn the_context_card_shows_where_antigravity_compacts_and_who_chose_it() {
        let count = Some(Tokens { context: 30_000, window: Some(1_048_576), ..Default::default() });
        let thread = an_agy_thread("gemini-4-neon", "idle", count.clone());
        let mut saved = BTreeMap::new();
        let shown = |saved: &BTreeMap<String, u64>, env: Option<&str>| agy_figures(&thread, saved, env).map(|f| (f.used, f.window, f.compacts_at, f.source));
        assert_eq!(shown(&saved, None), Some((30_000, Some(512_000), Some(512_000), Some("model-default".into()))));
        assert_eq!(shown(&saved, Some("700k")), Some((30_000, Some(700_000), Some(700_000), Some("env".into()))));
        saved.insert("gemini-4-neon".into(), 400_000);
        assert_eq!(shown(&saved, Some("700k")), Some((30_000, Some(400_000), Some(400_000), Some("settings".into()))));
        // Claude inside Antigravity: on Auto at 400k, as Claude Code's auto, still "model-default".
        let claude = an_agy_thread("claude-opus-5-5", "idle", Some(Tokens { context: 30_000, window: Some(1_000_000), ..Default::default() }));
        let on_claude = |saved: &BTreeMap<String, u64>| agy_figures(&claude, saved, None).map(|f| (f.window, f.compacts_at, f.source));
        assert_eq!(on_claude(&BTreeMap::new()), Some((Some(400_000), Some(400_000), Some("model-default".into()))));
        assert_eq!(on_claude(&BTreeMap::from([("claude-opus-5-5".to_string(), 800_000)])), Some((Some(800_000), Some(800_000), Some("settings".into()))));
        let other = an_agy_thread("gpt-oss-120b", "idle", Some(Tokens { context: 1, window: Some(131_072), ..Default::default() }));
        assert_eq!(agy_figures(&other, &saved, None).and_then(|f| f.source), Some("unknown-model".into()));
    }

    #[test]
    fn a_window_for_antigravity_is_picked_only_where_it_can_be() {
        let count = |context| Some(Tokens { context, window: Some(512_000), compacts_at: Some(512_000), ..Default::default() });
        assert_eq!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(30_000)), Some(400_000)), Ok("gemini-4-neon".into()));
        // The whole window is the model's own, not the smaller one the thread keeps.
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(30_000)), Some(1_000_000)).is_ok());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(30_000)), None).is_ok());
        assert!(agy_pick_for(&an_agy_thread("claude-opus-5-5", "idle", count(0)), Some(1_000_000)).is_ok());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(30_000)), Some(1_100_000)).is_err());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(30_000)), Some(90_000)).is_err());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "idle", count(380_000)), Some(400_000)).is_err());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "working", count(30_000)), Some(400_000)).is_err());
        assert!(agy_pick_for(&an_agy_thread("gemini-4-neon", "waiting", count(30_000)), None).is_err());
        assert!(agy_pick_for(&an_agy_thread("gpt-oss-120b", "idle", count(30_000)), Some(400_000)).is_err());
        let mut claude = an_agy_thread("gemini-4-neon", "idle", count(30_000));
        claude.agent = "claude".into();
        assert!(agy_pick_for(&claude, Some(400_000)).is_err());
        let mut no_model = an_agy_thread("gemini-4-neon", "idle", count(30_000));
        no_model.model = None;
        assert!(agy_pick_for(&no_model, Some(400_000)).is_err());
    }

    fn a_thread_of(agent: &str, model: &str, status: &str, tokens: Option<Tokens>) -> Thread {
        let mut thread = an_agy_thread(model, status, tokens);
        thread.agent = agent.into();
        thread
    }

    #[test]
    fn the_context_card_shows_where_codex_compacts_and_what_it_offers() {
        let count = |window| Some(Tokens { context: 30_000, window: Some(window), ..Default::default() });
        let thread = a_thread_of("codex", "gpt-6.3-astra", "idle", count(258_400));
        let mut saved = BTreeMap::new();
        let shown = |thread: &Thread, saved: &BTreeMap<String, u64>, limit| context::codex_figures(thread, saved, limit).map(|f| (f.window, f.compacts_at, f.source, f.sizes));
        assert_eq!(shown(&thread, &saved, None), Some((Some(258_400), Some(244_800), Some("model-default".into()), vec![200_000, 150_000, 100_000])));
        assert_eq!(shown(&thread, &saved, Some(180_000)).map(|s| (s.1, s.2)), Some((Some(180_000), Some("env".into()))));
        saved.insert("gpt-6.3-astra".into(), 150_000);
        assert_eq!(shown(&thread, &saved, Some(180_000)).map(|s| (s.0, s.1, s.2)), Some((Some(258_400), Some(150_000), Some("settings".into()))));
        let large = a_thread_of("codex", "gpt-6.3-astra", "idle", count(950_000));
        assert_eq!(shown(&large, &BTreeMap::new(), None).map(|s| (s.1, s.3)), Some((Some(900_000), vec![800_000, 600_000, 400_000, 200_000])));
        // No window said yet: nothing to offer.
        assert_eq!(shown(&a_thread_of("codex", "gpt-6.3-astra", "idle", None), &saved, None), None);
    }

    #[test]
    fn a_point_for_codex_is_picked_only_where_it_can_be() {
        let count = |context| Some(Tokens { context, window: Some(258_400), compacts_at: Some(244_800), ..Default::default() });
        assert_eq!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", count(30_000)), Some(200_000)), Ok("gpt-6.3-astra".into()));
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", count(30_000)), None).is_ok());
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", count(30_000)), Some(250_000)).is_err(), "past Codex's own 90%");
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", count(30_000)), Some(90_000)).is_err());
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", count(160_000)), Some(200_000)).is_err(), "no room");
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "working", count(30_000)), Some(200_000)).is_err());
        assert!(codex_pick_for(&a_thread_of("codex", "gpt-6.3-astra", "idle", None), Some(200_000)).is_err());
        assert!(codex_pick_for(&a_thread_of("pi", "gpt-6.3-astra", "idle", count(30_000)), Some(200_000)).is_err());
        let mut no_model = a_thread_of("codex", "gpt-6.3-astra", "idle", count(30_000));
        no_model.model = None;
        assert!(codex_pick_for(&no_model, Some(200_000)).is_err());
    }

    #[test]
    fn grok_says_what_it_is_and_where_a_thread_stands() {
        let said = |label: &str, value: &str| (label.to_string(), value.to_string());
        let about = |signed_in, plan: Option<&str>| agents::AgentStatus { version: Some("2.0.31".into()), signed_in, plan: plan.map(str::to_string), ..Default::default() };
        let servers = [McpServer { name: "linear".into(), state: McpState::On, tools: None, why: None }];
        let thread = a_thread_of(grok::ID, "grok-4.7", "idle", Some(Tokens { context: 11_500, window: Some(256_000), ..Default::default() }));
        let sections = grok_status(&about(Some(true), Some("SuperGrok")), &servers, Some(&thread));
        assert_eq!((sections.len(), sections[0].title.as_str(), sections[1].title.as_str()), (2, "Grok Build", "Context"));
        assert_eq!(labels(&sections[0])[..4], [said("Version", "2.0.31"), said("Plan", "SuperGrok"), said("Session ID", "s"), said("Model", "grok-4.7")]);
        assert!(labels(&sections[0]).len() == 5, "its servers in a row: {:?}", labels(&sections[0]));
        assert_eq!(labels(&sections[1]), [said("In use", "11.5k of 256k tokens")]);
        // At a project's home there is no thread to speak of.
        assert_eq!(labels(&grok_status(&about(Some(true), Some(grok::BY_KEY)), &[], None)[0]), [said("Version", "2.0.31"), said("Signed in with", "an API key")]);
        assert_eq!(labels(&grok_status(&about(Some(false), None), &[], None)[0])[1].0, "Signed in");
        let bare = a_thread_of(grok::ID, "grok-4.7", "idle", None);
        assert_eq!(grok_status(&about(None, None), &[], Some(&bare))[1].rows, [Row::said(GROK_NO_COUNT)]);
    }

    /// The card shows what fills the session where Grok said so, and the thread's own count where not.
    #[test]
    fn grok_s_context_card_has_what_fills_it() {
        let thread = a_thread_of(grok::ID, "grok-4.7", "idle", Some(Tokens { context: 11_500, window: Some(256_000), ..Default::default() }));
        let filled = json!({ "used": 12_000, "total": 200_000, "systemPromptTokens": 400, "toolDefinitionsTokens": 3_300, "messageTokens": 8_300 });
        let figures = grok_context(&thread, &filled, &BTreeMap::new(), None).unwrap();
        assert_eq!((figures.used, figures.window, figures.compacts_at), (12_000, Some(200_000), Some(170_000)));
        assert_eq!(figures.parts.iter().map(|part| (part.name.as_str(), part.tokens)).collect::<Vec<_>>(), [("Messages", 8_300), ("Tools", 3_300), ("System prompt", 400)]);
        let saved = BTreeMap::from([("grok-4.7".to_string(), 150_000)]);
        assert_eq!(grok_context(&thread, &filled, &saved, None).unwrap().compacts_at, Some(150_000));
        let unsaid = grok_context(&thread, &Value::Null, &BTreeMap::new(), None).unwrap();
        assert_eq!((unsaid.used, unsaid.window, unsaid.parts.len()), (11_500, Some(256_000), 0));
        // A thread Ruddy has no count of yet has Grok's.
        let bare = a_thread_of(grok::ID, "grok-4.7", "idle", None);
        assert_eq!(grok_context(&bare, &filled, &BTreeMap::new(), None).map(|figures| figures.used), Some(12_000));
        assert!(grok_context(&bare, &Value::Null, &BTreeMap::new(), None).is_none());
    }

    #[test]
    fn grok_s_usage_is_the_thread_and_the_plan() {
        let said = |label: &str, value: &str| (label.to_string(), value.to_string());
        let usage = grok::Usage { plan: Some("Free".into()), used: Some(58.5), resets_at: Some(5), beyond: Some("disabled".into()) };
        let home = grok_usage(&usage, None);
        assert_eq!((home.len(), home[0].title.as_str()), (1, "Plan limits"));
        let rows = labels(&home[0]);
        assert_eq!((rows[0].clone(), rows[1].0.as_str(), rows[2].clone()), (said("Plan", "Free"), "This period", said("Past the plan", "Off")));
        assert!(home[0].rows[1].percent.is_some());
        let thread = a_thread_of(grok::ID, "grok-4.7", "idle", Some(Tokens { context: 11_500, window: Some(256_000), ..Default::default() }));
        let both = grok_usage(&usage, Some(&thread));
        assert_eq!((both[0].title.as_str(), labels(&both[0]), both.len()), ("This thread", vec![said("In use", "11.5k of 256k tokens")], 2));
    }

    #[test]
    fn a_point_for_grok_is_kept_for_its_model_and_shown_in_its_threads_at_once() {
        let count = |context| Some(Tokens { context, window: Some(256_000), compacts_at: Some(217_600), ..Default::default() });
        let of = |status: &str, count: Option<Tokens>| a_thread_of(grok::ID, "grok-4.7", status, count);
        assert_eq!(grok_pick_for(&of("idle", count(30_000)), Some(200_000)), Ok("grok-4.7".into()));
        assert!(grok_pick_for(&of("idle", count(30_000)), Some(220_000)).is_err(), "past its own 85%");
        assert!(grok_pick_for(&of("idle", count(160_000)), Some(200_000)).is_err(), "no room");
        assert!(grok_pick_for(&of("working", count(30_000)), Some(200_000)).is_err());
        assert!(grok_pick_for(&of("idle", None), Some(200_000)).is_err());
        assert!(grok_pick_for(&a_thread_of("codex", "grok-4.7", "idle", count(30_000)), Some(200_000)).is_err());

        let (app, root) = crate::e2e::app_with_a_project();
        let named = |id: &str, model: &str, status: &str| Thread { id: id.into(), ..a_thread_of(grok::ID, model, status, count(30_000)) };
        let threads = [named("one", "grok-4.7", "idle"), named("two", "grok-4.7", "idle"), named("busy", "grok-4.7", "working"), named("other", "grok-4.6", "idle")];
        app.state::<AppState>().store.lock().unwrap().data.threads.extend(threads);
        let points = || ["one", "two", "busy", "other"].map(|id| crate::e2e::current(&app, id).tokens.unwrap().compacts_at.unwrap());
        let figures = set_grok_auto_compact(app.clone(), "one".into(), Some(150_000)).unwrap();
        assert_eq!((figures.compacts_at, figures.source.as_deref(), figures.sizes), (Some(150_000), Some("settings"), vec![200_000, 150_000, 100_000]));
        assert_eq!(points(), [150_000, 150_000, 217_600, 217_600], "the one at work has it from its next turn");
        assert_eq!(app.state::<AppState>().store.lock().unwrap().data.grok_auto_compact.get("grok-4.7"), Some(&150_000));
        assert!(set_grok_auto_compact(app.clone(), "one".into(), Some(90_000)).is_err());
        assert!(set_grok_auto_compact(app.clone(), "busy".into(), Some(150_000)).is_err());
        assert!(set_grok_auto_compact(app.clone(), "gone".into(), None).is_err());
        // Back to where it does by itself, or where the user's own settings for Grok say.
        let own = context::grok_resolve(256_000, None, context::grok_config_percent(Some("grok-4.7"))).0;
        assert_eq!(set_grok_auto_compact(app.clone(), "one".into(), None).unwrap().compacts_at, own);
        assert_eq!(points()[..2], [own.unwrap(), own.unwrap()]);
        assert!(app.state::<AppState>().store.lock().unwrap().data.grok_auto_compact.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_point_for_pi_is_written_as_what_it_keeps_free_unless_its_settings_say_otherwise() {
        let root = std::env::temp_dir().join(format!("ruddy-report-pi-{}-{}", std::process::id(), crate::model::new_id()));
        let (home, project) = (root.join("agent"), root.join("project"));
        std::fs::create_dir_all(project.join(".pi")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let cwd = project.to_string_lossy().to_string();
        let model = "openai/gpt-6.3";
        let count = |context| Some(Tokens { context, window: Some(272_000), compacts_at: Some(255_616), ..Default::default() });
        let thread = a_thread_of("pi", model, "idle", count(30_000));
        assert_eq!(pi_pick_for(&thread, &cwd, Some(&home), Some(200_000)), Ok((model.to_string(), Some(72_000))));
        assert_eq!(pi_pick_for(&thread, &cwd, Some(&home), None), Ok((model.to_string(), None)));
        assert!(pi_pick_for(&thread, &cwd, Some(&home), Some(260_000)).is_err(), "Pi keeps 16,384 free at least");
        assert!(pi_pick_for(&a_thread_of("pi", model, "idle", count(170_000)), &cwd, Some(&home), Some(200_000)).is_err());
        assert!(pi_pick_for(&a_thread_of("pi", model, "waiting", count(30_000)), &cwd, Some(&home), Some(200_000)).is_err());
        assert!(pi_pick_for(&a_thread_of("codex", model, "idle", count(30_000)), &cwd, Some(&home), Some(200_000)).is_err());
        // Picked: the card shows it, from Pi's settings.
        let (_, reserve) = pi_pick_for(&thread, &cwd, Some(&home), Some(200_000)).unwrap();
        context::pi_set_model_reserve(&home, model, reserve).unwrap();
        let shown = context::pi_figures(&thread, &cwd, Some(&home)).unwrap();
        assert_eq!((shown.compacts_at, shown.source.as_deref(), shown.sizes), (Some(200_000), Some("settings"), vec![200_000, 150_000, 100_000]));
        // Turned off, or set by a project Pi trusts: shown, and not picked.
        std::fs::write(home.join("settings.json"), r#"{ "compaction": { "enabled": false } }"#).unwrap();
        assert_eq!(context::pi_figures(&thread, &cwd, Some(&home)).map(|f| (f.compacts_at, f.source)), Some((None, Some("disabled".into()))));
        assert!(pi_pick_for(&thread, &cwd, Some(&home), Some(200_000)).is_err());
        std::fs::write(home.join("settings.json"), "{}").unwrap();
        std::fs::write(home.join("trust.json"), serde_json::to_string(&json!({ project.canonicalize().unwrap().to_string_lossy(): true })).unwrap()).unwrap();
        std::fs::write(project.join(".pi/settings.json"), r#"{ "compaction": { "reserveTokens": 50000 } }"#).unwrap();
        assert_eq!(context::pi_figures(&thread, &cwd, Some(&home)).map(|f| (f.compacts_at, f.source)), Some((Some(222_000), Some("project".into()))));
        assert!(pi_pick_for(&thread, &cwd, Some(&home), None).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    fn labels(section: &Section) -> Vec<(String, String)> {
        section.rows.iter().map(|row| (row.label.clone().unwrap_or_default(), row.value.clone())).collect()
    }

    #[test]
    fn a_written_time_is_the_same_moment_in_any_zone() {
        assert_eq!(epoch_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_ms("2000-01-01T00:00:00+00:00"), Some(946_684_800_000));
        assert_eq!(epoch_ms("2000-01-01T01:00:00+01:00"), Some(946_684_800_000));
        assert_eq!(epoch_ms("1999-12-31T19:00:00.250-05:00"), Some(946_684_800_250));
        // A leap day, and the day after it.
        assert_eq!(epoch_ms("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        assert_eq!(epoch_ms("2024-03-01T00:00:00Z"), Some(1_709_251_200_000));
        // What Claude Code 2.1.326 wrote for a weekly limit.
        assert_eq!(epoch_ms("2026-12-04T17:00:00.394331+00:00"), Some(1_796_403_600_394));
        assert_eq!(epoch_ms("next week"), None);
        assert_eq!(epoch_ms("2026-13-04T17:00:00Z"), None);
        assert_eq!(epoch_ms("2026-12-04T17:00:00"), None);
    }

    #[test]
    fn claude_codes_status_keeps_what_says_something_here() {
        // The shape Claude Code 2.1.326 answered `get_status` with.
        let body = json!({ "sections": [
            { "title": "Session", "rows": [
                { "label": "Version", "value": "2.1.326" },
                { "label": "Session ID", "value": "ea5a74ba" },
                { "label": "Session kind", "value": "interactive" },
                { "label": "Peer address", "value": "uds:/tmp/cc-socks/1.sock" },
                { "label": "cwd", "value": "/work/project" },
                { "label": "Login method", "value": "Claude Max account" },
                { "label": "Email", "value": "someone@example.com" },
                { "label": "Anthropic base URL", "value": "https://api.anthropic.com" },
            ] },
            { "title": "Environment", "rows": [
                { "label": "Model", "value": "claude-haiku-5-5" },
                { "label": "MCP servers", "value": "6 need auth, 2 failed · /mcp" },
                { "label": "Auto mode server", "value": "Disabled" },
                { "value": "A row that is a sentence · and stays whole." },
                { "label": "Empty", "value": " " },
            ] },
        ] });
        let section = claude_status(&body).unwrap();
        assert_eq!(section.title, "Claude Code");
        let rows = labels(&section);
        let named: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(named, ["Version", "Session ID", "Login method", "Email", "Model", "MCP servers", ""]);
        assert_eq!(rows[5].1, "6 need auth, 2 failed");
        assert_eq!(rows[6].1, "A row that is a sentence · and stays whole.");
        assert_eq!(claude_status(&json!({})), None);
        assert_eq!(claude_status(&json!({ "sections": [] })), None);
    }

    #[test]
    fn the_context_says_how_full_it_is_and_what_fills_it() {
        let body = json!({ "totalTokens": 36978, "maxTokens": 1_000_000, "percentage": 4, "categories": [
            { "name": "System prompt", "tokens": 3758, "kind": "used" },
            { "name": "System tools", "tokens": 16740, "kind": "used" },
            { "name": "System tools (deferred)", "tokens": 20636, "kind": "deferred", "isDeferred": true },
            { "name": "MCP tools", "tokens": 0, "kind": "used" },
            { "name": "Messages", "tokens": 9860, "kind": "used" },
            { "name": "Autocompact buffer", "tokens": 33000, "kind": "buffer" },
            { "name": "Free space", "tokens": 930_022, "kind": "free" },
        ] });
        let section = claude_context(&body).unwrap();
        assert_eq!(section.rows[0], Row { label: Some("In use".into()), value: "37k of 1m tokens".into(), percent: Some(4), resets_at: None });
        assert_eq!(labels(&section)[1..], [("System tools".into(), "16.7k".into()), ("Messages".into(), "9.9k".into()), ("System prompt".into(), "3.8k".into())]);
        // An older answer names no kinds: what is held back and what is free still fill nothing.
        let older = json!({ "totalTokens": 10, "maxTokens": 200, "categories": [
            { "name": "Messages", "tokens": 10 },
            { "name": "Tools (deferred)", "tokens": 50, "isDeferred": true },
            { "name": "Free space", "tokens": 190 },
        ] });
        assert_eq!(labels(&claude_context(&older).unwrap()), [("In use".into(), "10 of 200 tokens".into()), ("Messages".into(), "10".into())]);
        assert_eq!(claude_context(&json!({ "totalTokens": 10 })), None);
    }

    #[test]
    fn claude_codes_usage_is_the_thread_and_the_plan() {
        let body = json!({
            "session": { "total_cost_usd": 0.00504539, "total_lines_added": 12, "total_lines_removed": 3, "model_usage": {
                "claude-haiku-5-5": { "inputTokens": 4, "outputTokens": 85, "cacheReadInputTokens": 50_000, "cacheCreationInputTokens": 1_996 },
                "claude-opus-5-5": { "inputTokens": 1000, "outputTokens": 915 },
            } },
            "subscription_type": "max", "rate_limits_available": true,
            "rate_limits": {
                "limits": [
                    { "kind": "weekly_all", "group": "weekly", "percent": 27, "resets_at": "2026-12-04T17:00:00.394331+00:00", "scope": null },
                    { "kind": "weekly_scoped", "group": "weekly", "percent": 42.6, "resets_at": "2026-12-04T17:00:00+00:00", "scope": { "model": { "id": null, "display_name": "Opus" } } },
                    { "kind": "five_hour", "group": "session", "percent": 140, "resets_at": "soon" },
                    { "kind": "burst_window", "percent": 1 },
                    { "kind": "broken" },
                ],
                "extra_usage": { "is_enabled": true, "monthly_limit": 3000, "used_credits": 125, "decimal_places": 2, "currency": "USD" },
            },
        });
        let spent = claude_spent(&body["session"]);
        assert_eq!(labels(&spent), [
            ("Tokens".into(), "53k read · 1k written".into()),
            ("Cost at API prices".into(), "$0.01".into()),
            ("Lines changed".into(), "+12 −3".into()),
        ]);
        let limits = claude_limits(&body);
        assert_eq!(limits.rows[0], Row { label: Some("This week".into()), value: "27% used".into(), percent: Some(27), resets_at: Some(1_796_403_600_394) });
        assert_eq!((limits.rows[1].label.as_deref(), limits.rows[1].percent), (Some("This week · Opus"), Some(43)));
        // More than all of it is all of it, and a time that cannot be read is left out.
        assert_eq!(limits.rows[2], Row { label: Some("5-hour window".into()), value: "100% used".into(), percent: Some(100), resets_at: None });
        assert_eq!(limits.rows[3].label.as_deref(), Some("Burst window"));
        assert_eq!(labels(&limits)[4], ("Extra usage this month".into(), "$1.25 of $30.00".into()));
        assert_eq!(limits.rows.len(), 5);

        // A thread with nothing counted, and a sign-in with no plan, say so.
        assert_eq!(labels(&claude_spent(&json!({ "total_cost_usd": 0, "model_usage": {} }))), [(String::new(), "Claude Code has counted nothing for this thread yet.".into())]);
        assert_eq!(claude_spent(&json!({ "total_cost_usd": 0.001, "model_usage": { "m": { "inputTokens": 5, "outputTokens": 1 } } })).rows[1].value, "under $0.01");
        let none = claude_limits(&json!({ "rate_limits_available": false, "rate_limits": null }));
        assert_eq!(none.rows, [Row::said("This sign-in has no plan limits: it pays for what it uses.")]);
        assert_eq!(claude_limits(&json!({ "rate_limits": { "limits": [] } })).rows, [Row::said("Claude Code reported no limits just now.")]);
    }

    fn a_codex_thread(count: Option<Tokens>) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "codex", "sessionId": "01a22b07", "model": "gpt-6-luna", "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap();
        thread.tokens = count;
        thread
    }

    #[test]
    fn codex_says_who_is_signed_in_and_how_full_the_thread_is() {
        // The shapes Codex 0.171 answered `account/read` and `thread/tokenUsage/updated` with.
        let account = json!({ "account": { "type": "chatgpt", "email": "someone@example.com", "planType": "pro", "workspaceName": null }, "requiresOpenaiAuth": true });
        let count = Tokens { input: 39_896, cached: 32_768, output: 10, context: 19_977, window: Some(258_400), compacts_at: None };
        let thread = a_codex_thread(Some(count.clone()));
        let sections = codex_status(&account, Some(&thread), Some("0.171.0".into()));
        assert_eq!(labels(&sections[0]), [
            ("Version".into(), "0.171.0".into()),
            ("Account".into(), "someone@example.com".into()),
            ("Plan".into(), "Pro".into()),
            ("Session ID".into(), "01a22b07".into()),
            ("Model".into(), "gpt-6-luna".into()),
        ]);
        assert_eq!(sections[1].title, "Context");
        assert_eq!(sections[1].rows, [Row { label: Some("In use".into()), value: "20k of 258.4k tokens".into(), percent: Some(8), resets_at: None }]);

        // A thread from before the count was kept says so, and a project's home has no thread to speak of.
        assert_eq!(codex_status(&account, Some(&a_codex_thread(None)), None)[1].rows, [Row::said(NO_COUNT)]);
        let home = codex_status(&json!({ "account": { "type": "apiKey" } }), None, None);
        assert_eq!((home.len(), labels(&home[0])), (1, vec![("Signed in with".to_string(), "an API key".to_string())]));
        assert!(codex_status(&Value::Null, None, None).is_empty());
        assert_eq!(context_row(Some(&Tokens { window: None, ..count }), NO_COUNT).value, "20k tokens");
    }

    fn a_server(name: &str, state: McpState, tools: Option<usize>, why: Option<&str>) -> McpServer {
        McpServer { name: name.into(), state, tools, why: why.map(str::to_string) }
    }

    #[test]
    fn an_mcp_server_is_a_row_that_says_how_it_stands() {
        let row = |state: McpState, tools: Option<usize>, why: Option<&str>| mcp_row(&a_server("docs", state, tools, why)).value;
        assert_eq!(row(McpState::Connected, Some(43), None), "Connected · 43 tools");
        assert_eq!(row(McpState::Connected, Some(1), None), "Connected · 1 tool");
        assert_eq!(row(McpState::On, Some(1540), None), "On · 1,540 tools");
        assert_eq!(row(McpState::On, Some(0), None), "On · no tools");
        assert_eq!(row(McpState::On, None, None), "On");
        assert_eq!(row(McpState::Connecting, Some(0), None), "Connecting");
        assert_eq!(row(McpState::SignIn, Some(0), Some("auth required")), "Needs sign-in");
        assert_eq!(row(McpState::Off, Some(0), None), "Off");
        // Only the first line of what went wrong, and not all of a long one.
        assert_eq!(row(McpState::Failed, Some(0), Some("spawn npx ENOENT\nat line 1")), "Failed: spawn npx ENOENT");
        assert_eq!(row(McpState::Failed, None, None), "Failed");
        assert_eq!(row(McpState::Failed, None, Some(&"x".repeat(900))).chars().count(), "Failed: ".len() + WHY + 1);
        assert_eq!(row(McpState::Other("shutting_down".into()), None, None), "Shutting down");

        assert_eq!(mcp_section("Codex", &[]), Section { title: "Codex".into(), rows: vec![Row::said("No MCP servers are set up for Codex.")] });
        let listed = mcp_section(agy::NAME, &[a_server("api", McpState::Off, None, None), a_server("gh", McpState::On, None, None)]);
        assert_eq!((listed.title.as_str(), labels(&listed)), ("Antigravity", vec![("api".into(), "Off".into()), ("gh".into(), "On".into())]));
    }

    #[test]
    fn claude_codes_mcp_servers_are_read_and_waited_for() {
        // What Claude Code 2.1.354 answered `mcp_status` with, cut short.
        let body = json!({ "mcpServers": [
            { "name": "claude-artifacts", "status": "connected", "config": { "type": "http", "url": "https://example.com", "headers": { "key": "secret" } }, "tools": [{ "name": "a" }, { "name": "b" }], "scope": "dynamic" },
            { "name": "plugin:design:slack", "status": "needs-auth" },
            { "name": "plugin:design:gmail", "status": "failed", "error": "No URL configured for this server" },
            { "name": "old", "status": "disabled" },
        ] });
        let servers = claude_mcp(&body).unwrap();
        assert_eq!(labels(&mcp_section("Claude Code", &servers)), [
            ("claude-artifacts".to_string(), "Connected · 2 tools".to_string()),
            ("plugin:design:slack".into(), "Needs sign-in".into()),
            ("plugin:design:gmail".into(), "Failed: No URL configured for this server".into()),
            ("old".into(), "Off".into()),
        ]);
        assert_eq!(claude_mcp(&json!({ "mcpServers": [] })), Some(vec![]));
        assert_eq!(claude_mcp(&json!({})), None);

        assert!(!claude_mcp_settling(&body));
        assert!(claude_mcp_settling(&json!({ "mcpServers": [{ "name": "x", "status": "pending" }] })));
        assert!(claude_mcp_settling(&json!({ "mcpServers": [], "connectorsPending": true })));

        // One that does not know the request says it on its status screen, all in one row.
        let status = json!({ "sections": [{ "title": "Environment", "rows": [{ "label": "Model", "value": "claude-opus-5-6" }, { "label": "MCP servers", "value": "7 pending, 2 failed · /mcp" }] }] });
        assert_eq!(labels(&claude_mcp_said(&status)), [("MCP servers".to_string(), "7 pending, 2 failed".to_string())]);
        assert_eq!(claude_mcp_said(&json!({ "sections": [] })).rows, [Row::said("No MCP servers are set up for Claude Code.")]);
    }

    #[test]
    fn claude_code_is_asked_again_until_its_servers_have_settled() {
        let answer = |status: &str| json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "mcp", "response": { "mcpServers": [{ "name": "x", "status": status }] } } }).to_string();
        let ask = |lines: &[String], settles: Duration| {
            let mut asked = Vec::new();
            let said = settled_over(&mut asked, std::io::Cursor::new(lines.join("\n")), Duration::from_secs(5), settles);
            (said.map(|body| body["mcpServers"][0]["status"].as_str().unwrap_or_default().to_string()), String::from_utf8(asked).unwrap().lines().count())
        };
        let long = Duration::from_secs(5);
        let other = json!({ "type": "system", "subtype": "hook_started" }).to_string();
        assert_eq!(ask(&[other, answer("pending"), answer("connected")], long), (Ok("connected".into()), 2));
        // Out of time, or gone while a server was on its way: what it said last is shown.
        assert_eq!(ask(&[answer("pending"), answer("connected")], Duration::ZERO), (Ok("pending".into()), 1));
        assert_eq!(ask(&[answer("pending")], long).0, Ok("pending".into()));
        // One that does not know the request, or says nothing.
        let refused = json!({ "type": "control_response", "response": { "subtype": "error", "request_id": "mcp", "error": "Unknown request" } }).to_string();
        assert_eq!(ask(&[refused], long).0, Err("Unknown request".into()));
        assert_eq!(ask(&[], long).0, Err("Claude Code did not answer.".into()));
    }

    #[test]
    fn codexs_status_names_its_mcp_servers_in_a_row() {
        let servers = [
            a_server("a", McpState::On, Some(3), None),
            a_server("b", McpState::Failed, Some(0), Some("gone")),
            a_server("c", McpState::On, Some(1), None),
            a_server("d", McpState::SignIn, None, None),
        ];
        let account = json!({ "account": { "type": "apiKey" } });
        let sections = with_mcp(codex_status(&account, Some(&a_codex_thread(None)), None), &servers);
        assert_eq!(labels(&sections[0]).last(), Some(&("MCP servers".to_string(), "2 on, 1 failed, 1 needs sign-in".to_string())));
        assert_eq!(sections[1].title, "Context");
        // With none, or with nothing else to say.
        assert_eq!(with_mcp(codex_status(&account, None, None), &[]), codex_status(&account, None, None));
        assert_eq!(with_mcp(Vec::new(), &servers[..1])[0].rows, [Row::new("MCP servers", "1 on")]);
    }

    #[test]
    fn pis_mcp_card_says_what_is_wrong_with_its_settings() {
        let broken = "/work/.pi/mcp.json: Unexpected end of JSON input".to_string();
        assert_eq!(pi_mcp(&(vec![], vec![]))[0].rows, [Row::said("No MCP servers are set up for Pi.")]);
        assert_eq!(pi_mcp(&(vec![], vec![broken.clone()]))[0].rows, [Row::said(&broken)]);
        let both = pi_mcp(&(vec![a_server("x", McpState::Connected, Some(2), None)], vec![broken.clone()]));
        assert_eq!(both[0].rows, [Row::new("x", "Connected · 2 tools"), Row::said(&broken)]);
    }

    #[test]
    fn an_mcp_failure_never_shows_an_address_a_key_or_a_piece_of_a_file() {
        let safe = |said: &str| safe_words(said, WHY);
        for (said, shown) in [
            ("fetch failed: https://bob:hunter2@api.test/mcp?api_key=abc123 (401).", "fetch failed: [address] (401)."),
            ("POST \"https://api.test/s/zzz\", refused", "POST \"[address]\", refused"),
            ("No answer from api.test/mcp?session=abc", "No answer from api.test/mcp?[hidden]"),
            ("Authorization: Bearer abc.def was refused", "Authorization: Bearer [hidden] was refused"),
            ("Authorization: Basic Ym9iOmh1bnRlcg== refused", "Authorization: Basic [hidden] refused"),
            ("Incorrect API key provided: sk-proj-fake1234.", "Incorrect API key provided: [hidden]."),
            ("Invalid API key: hunter2", "Invalid API key: [hidden]"),
            ("env GITHUB_TOKEN=ghp_fake TEAM=\"red blue\" npx x failed", "env GITHUB_TOKEN=[hidden] TEAM=[hidden] npx x failed"),
            ("token = hunter2 is not valid", "token = [hidden] is not valid"),
            ("srv --api-key hunter2 exited with 1", "srv --api-key [hidden] exited with 1"),
            ("bad value 0123456789abcdef0123456789abcdef", "bad value [hidden]"),
            ("bob:hunter2@db.test refused", "[hidden] refused"),
            ("answered {\"password\": \"hunter2\"}", "answered …"),
            ("got \"password\": \"hunter2\"", "got …"),
            ("/work/.pi/mcp.json: Unexpected token 'h', ...\"en\": hunter2\n}\" is not valid JSON", "/work/.pi/mcp.json: Invalid JSON"),
            ("Unexpected token 'h', \"hunter2\" is not valid JSON", "Invalid JSON"),
        ] {
            assert_eq!(safe(said), shown);
        }
        // What gives nothing away stays as it was said.
        for plain in [
            "spawn /nonexistent/x ENOENT",
            "command not found: npx",
            "MCP startup failed: handshaking with MCP server failed: connection closed",
            "No URL configured for this server",
            "A Bearer token is needed",
            "/work/.pi/mcp.json: Unexpected end of JSON input",
            "mcp.json: server \"docs\" has no command",
            "Can't reach localhost:3000",
        ] {
            assert_eq!(safe(plain), plain);
        }
        // In the rows of the card, which Copy takes too.
        let failed = a_server("x", McpState::Failed, None, Some("401 from https://api.test/?key=hunter2"));
        let shown = pi_mcp(&(vec![failed], vec!["mcp.json: TOKEN=hunter2 is not a setting".into()]));
        assert_eq!(shown[0].rows, [Row::new("x", "Failed: 401 from [address]"), Row::said("mcp.json: TOKEN=[hidden] is not a setting")]);
    }

    /// Asks the agents on this machine, signed in as the user. No turn is started and no model is called:
    ///
    ///     cargo test -- --ignored --nocapture the_real_agents_name_their_mcp_servers
    #[test]
    #[ignore]
    fn the_real_agents_name_their_mcp_servers() {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let claude = claude_mcp_settled(&folder).unwrap();
        assert!(!claude_mcp_settling(&claude), "{claude:#}");
        println!("{:#?}", labels(&mcp_section("Claude Code", &claude_mcp(&claude).unwrap())));
        let codex = codex::mcp_servers(&folder, Duration::from_secs(20)).unwrap();
        println!("{:#?}\n{:?}", labels(&mcp_section("Codex", &codex)), mcp_summary(&codex));
        println!("{:#?}", mcp_section(agy::NAME, &agy::mcp_servers(&folder).unwrap()));
        println!("{:#?}", pi_mcp(&pi::mcp_servers(&folder).unwrap()));
    }

    #[test]
    fn codexs_usage_is_the_thread_and_the_plan() {
        let limits = json!({ "rateLimits": {
            "primary": { "usedPercent": 9, "windowDurationMins": 10080, "resetsAt": 1_796_256_554u64 },
            "secondary": null,
            "credits": { "hasCredits": true, "unlimited": false, "balance": "62500.0000000000" },
            "planType": "pro",
        } });
        let thread = a_codex_thread(Some(Tokens { input: 39_896, cached: 32_768, output: 10, context: 19_977, window: Some(258_400), compacts_at: None }));
        let sections = codex_usage(&limits, Some(&thread));
        assert_eq!(labels(&sections[0]), [("Tokens".into(), "39.9k read (32.8k from the cache) · 10 written".into())]);
        assert_eq!(sections[1].rows[0], Row { label: Some("This week".into()), value: "9% used".into(), percent: Some(9), resets_at: Some(1_796_256_554_000) });
        assert_eq!(labels(&sections[1])[1], ("Credits".into(), "62,500".into()));

        // At a project's home there is no thread, and a sign-in without a plan says so.
        let home = codex_usage(&Value::Null, None);
        assert_eq!((home.len(), home[0].rows.clone()), (1, vec![Row::said("Codex reported no limits for this sign-in.")]));
        assert_eq!(codex_usage(&Value::Null, Some(&a_codex_thread(None)))[0].rows, [Row::said(NO_COUNT)]);
        assert_eq!(codex_usage(&json!({ "rateLimits": { "credits": { "unlimited": true } } }), None)[0].rows, [Row::new("Credits", "Unlimited")]);
        let windows: Vec<String> = [Some(300), Some(1440), Some(4320), Some(120), Some(45), None].into_iter().map(window_name).collect();
        assert_eq!(windows, ["5-hour window", "Today", "3-day window", "2-hour window", "45-minute window", "Limit"]);
        assert_eq!((grouped(0), grouped(999), grouped(1000), grouped(1_234_567)), ("0".into(), "999".into(), "1,000".into(), "1,234,567".into()));
    }
}
