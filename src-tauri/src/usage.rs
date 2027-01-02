//! How much of each agent's plan is used, for the Usage line at the projects' foot and what it opens.
//!
//! Only the agents' own commands are asked, as `/usage` asks them (`report.rs`): Claude Code's
//! `get_usage`, Codex's `account/rateLimits/read`, `agy usage` and `grok usage`. Ruddy reads no sign-in file, no
//! keychain and no address of its own for it, no model is called, and none of the plan is used.
//! DeepSeek Harness and Pi have no plan limits to ask for: the window says so from their status.
//!
//! What was said last is kept, in memory and in `~/.ruddy/usage-cache.json`, so the window shows it
//! at once while the agents are asked again. Each agent is asked on a thread of its own and told of
//! as it answers (`ruddy:usage`), one question at a time, and by itself no more often than `COOLDOWN`.

use crate::{agy, codex, grok, model::now_ms, report, runner, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The agents that have a plan to ask about. No other agent is ever asked here.
const PLANS: [&str; 4] = ["claude", "codex", agy::ID, grok::ID];

/// How long an agent is left alone after it was asked, in ms, unless the user asks: also when it
/// did not answer, so one that fails is not asked at every turn.
const COOLDOWN: u64 = 90_000;

const FIVE_HOURS: u64 = 300;
const WEEK: u64 = 10_080;

/// The most of an agent's own words about a failure that is kept.
const SAID: usize = 160;

/// Where an agent's plan stands. What `AgentStatus` says already (not installed, signed out, an
/// agent with no plan) the window takes from there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    Ok,
    /// The sign-in pays for what it uses.
    NoPlan,
    SignedOut,
    /// It did not say. The windows are those it said last.
    Error,
}

/// One limit of a plan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// In a row: `5h`, `7d Opus`, `Gemini 5h`.
    pub label: String,
    /// In full, as `/usage` has it: `5-hour window`, `This week · Opus`.
    pub name: String,
    /// The model or the family of models it is for, where it is not for all of them.
    pub group: Option<String>,
    /// 0 to 100, for every agent: Antigravity says what is left, which is turned over here.
    pub used_percent: u8,
    /// How long it is, where that is known and always the same.
    pub window_mins: Option<u64>,
    /// When it starts again from nothing, in milliseconds since 1970.
    pub resets_at: Option<u64>,
}

/// What is used beside the plan: Claude Code's extra usage this month, or Codex's credits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credits {
    /// Money used this month, and the most that may be.
    pub used: Option<f64>,
    pub limit: Option<f64>,
    /// The currency of both, `USD`.
    pub currency: Option<String>,
    /// Credits that are left.
    pub balance: Option<f64>,
    pub unlimited: bool,
}

/// One agent's plan. This is all that is kept: no email, path, key or answer of an agent's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentUsage {
    pub agent_id: String,
    pub status: Standing,
    /// `Max`, `Pro`. The window has the status's own word where this has none.
    pub plan_label: Option<String>,
    pub windows: Vec<Window>,
    pub credits: Option<Credits>,
    /// When the windows were said, in milliseconds since 1970.
    pub fetched_at: Option<u64>,
    /// Why it did not say when it was asked last (`plain_words`).
    pub error: Option<String>,
}

/// What the window is told: every plan that is known, and who is being asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Goes up with every change: of two views, the window keeps the one with the higher number.
    pub seq: u64,
    pub agents: Vec<AgentUsage>,
    pub asking: Vec<String>,
}

/// An agent that is being asked.
#[derive(Clone, Copy, Debug, Default)]
struct Asking {
    /// Its account changed since: what it answers is not this one's, and is let go.
    void: bool,
    /// It was wanted again after that.
    again: bool,
}

#[derive(Default)]
struct Known {
    seq: u64,
    agents: BTreeMap<String, AgentUsage>,
    asking: BTreeMap<String, Asking>,
    /// When each was asked last, in milliseconds since 1970.
    asked: BTreeMap<String, u64>,
}

impl Known {
    fn view(&self) -> View {
        let known = |id: &&str| self.agents.get(*id).cloned();
        View { seq: self.seq, agents: PLANS.iter().filter_map(known).collect(), asking: self.asking.keys().cloned().collect() }
    }
}

/// The file, as it is written. Another version is not read.
#[derive(Serialize, Deserialize)]
struct Kept {
    v: u32,
    agents: Vec<Value>,
}

const VERSION: u32 = 1;

/// The plans as they were said last, and who is being asked.
pub struct Usage {
    known: Mutex<Known>,
    /// Held while the file is written: agents that answer together write one after the other.
    file: Mutex<PathBuf>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Usage {
    /// What `file` kept from the last run. One that is missing or unreadable is nothing kept.
    pub fn at(file: PathBuf) -> Self {
        let kept = fs::read(&file).ok().and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok()).filter(|kept| kept.v == VERSION);
        let agents = kept
            .into_iter()
            .flat_map(|kept| kept.agents)
            .filter_map(|agent| serde_json::from_value::<AgentUsage>(agent).ok())
            .filter(|agent| PLANS.contains(&agent.agent_id.as_str()))
            .map(|agent| (agent.agent_id.clone(), agent))
            .collect();
        Self { known: Mutex::new(Known { agents, ..Default::default() }), file: Mutex::new(file) }
    }

    pub fn view(&self) -> View {
        lock(&self.known).view()
    }

    /// Whether the caller is to ask this agent now. Not one that is being asked already, nor, unless
    /// `force`, one that was asked a moment ago.
    fn begin(&self, agent: &str, force: bool, now: u64) -> bool {
        if !PLANS.contains(&agent) {
            return false;
        }
        let mut known = lock(&self.known);
        if let Some(asking) = known.asking.get_mut(agent) {
            // Whoever asks it now asks once more when the answer that is on its way is let go.
            asking.again |= asking.void;
            return false;
        }
        let last = known.asked.get(agent).copied().max(known.agents.get(agent).and_then(|agent| agent.fetched_at));
        // A time that has not come yet is of a clock that was put back.
        if !force && last.is_some_and(|last| last <= now && now - last < COOLDOWN) {
            return false;
        }
        known.asked.insert(agent.into(), now);
        known.asking.insert(agent.into(), Asking::default());
        known.seq += 1;
        true
    }

    /// Takes the answer. True: it was another account's, and the agent is to be asked again.
    fn finish(&self, agent: &str, answer: Result<AgentUsage, String>, now: u64) -> bool {
        let mut known = lock(&self.known);
        known.seq += 1;
        let asked = known.asking.remove(agent).unwrap_or_default();
        if asked.void {
            if asked.again {
                known.asked.insert(agent.into(), now);
                known.asking.insert(agent.into(), Asking::default());
            }
            return asked.again;
        }
        let next = match answer {
            Ok(said) => AgentUsage { agent_id: agent.into(), fetched_at: Some(now), error: None, ..said },
            // What it said before stays, with the time it said it.
            Err(why) => AgentUsage {
                agent_id: agent.into(),
                status: Standing::Error,
                error: Some(plain_words(&why)),
                ..known.agents.remove(agent).unwrap_or_default()
            },
        };
        known.agents.insert(agent.into(), next);
        false
    }

    /// Lets go of what an agent said: it is signed out, or in with another account. What it is
    /// answering now is let go too.
    fn forget(&self, agent: &str) {
        let mut known = lock(&self.known);
        known.agents.remove(agent);
        known.asked.remove(agent);
        if let Some(asking) = known.asking.get_mut(agent) {
            *asking = Asking { void: true, again: false };
        }
        known.seq += 1;
    }

    /// Writes the file anew, through a file beside it, so a crash leaves the old one whole. A plan
    /// that cannot be kept is asked for again at the next launch, so nothing is said of it.
    fn save(&self) {
        let file = lock(&self.file);
        // Read once the file is ours, so the last to write has the newest.
        let agents = lock(&self.known).agents.values().filter_map(|agent| serde_json::to_value(agent).ok()).collect();
        let write = || -> std::io::Result<()> {
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir)?;
            }
            let tmp = file.with_extension("json.tmp");
            fs::write(&tmp, serde_json::to_vec_pretty(&Kept { v: VERSION, agents })?)?;
            fs::rename(&tmp, &*file)
        };
        let _ = write();
    }

    /// Asks an agent that `begin` gave the caller, keeps what it says, and tells of it.
    fn work(&self, agent: &str, ask: impl Fn() -> Result<AgentUsage, String>, tell: impl Fn(View)) {
        loop {
            // A question that breaks is one that was not answered: the window must not wait on it.
            let answer = catch_unwind(AssertUnwindSafe(&ask)).unwrap_or_else(|_| Err(UNSAID.into()));
            let again = self.finish(agent, answer, now_ms());
            if !again {
                self.save();
            }
            tell(self.view());
            if !again {
                return;
            }
        }
    }
}

/// What to say of a failure that said nothing that can be shown.
const UNSAID: &str = "It did not say how much is used.";

/// Why an agent did not answer, without what is private: `report::safe_words` hides addresses, keys
/// and tokens; an email goes too, and from a path on nothing is kept, since a folder's name can
/// have spaces.
fn plain_words(said: &str) -> String {
    let said = report::safe_words(said, SAID);
    let mut words = Vec::new();
    for word in said.split(' ') {
        if word.contains(['/', '\\']) {
            words.push("…");
            break;
        }
        words.push(if word.contains('@') { "[hidden]" } else { word });
    }
    let kept = words.join(" ");
    if kept.chars().any(char::is_alphanumeric) { kept } else { UNSAID.into() }
}

/// A short name an agent gives a plan or a model. None for what does not look like one.
fn short_name(said: &Value) -> Option<String> {
    let name = said.as_str()?.trim();
    let plain = !name.is_empty() && name.chars().count() <= 40 && !name.contains(['@', '/', '\\', '\n']);
    plain.then(|| name.to_string())
}

/// So much of a limit, as a whole number of percent.
fn percent(used: f64) -> u8 {
    used.round().clamp(0.0, 100.0) as u8
}

/// A window's length as a row has it: `5h`, `7d`.
fn short_length(minutes: u64) -> String {
    match minutes {
        long if long % 1440 == 0 => format!("{}d", long / 1440),
        long if long % 60 == 0 => format!("{}h", long / 60),
        long => format!("{long}m"),
    }
}

/// Reads Claude Code's answer to `get_usage`.
fn claude_usage(said: &Value) -> Result<AgentUsage, String> {
    let plan_label = short_name(&said["subscription_type"]).map(|plan| report::words(&plan));
    if said["rate_limits_available"] == false {
        return Ok(AgentUsage { status: Standing::NoPlan, plan_label, ..Default::default() });
    }
    let limits = &said["rate_limits"];
    let mut windows: Vec<Window> = limits["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|limit| {
            let used_percent = percent(limit["percent"].as_f64()?);
            let kind = limit["group"].as_str().or(limit["kind"].as_str()).unwrap_or_default();
            let window_mins = match kind {
                "session" | "five_hour" => Some(FIVE_HOURS),
                "daily" => Some(1440),
                "weekly" => Some(WEEK),
                _ => None,
            };
            let (label, name) = match (window_mins, kind) {
                (Some(minutes), _) => (short_length(minutes), report::window_name(window_mins)),
                // Months are not all as long as each other, so this one has no length.
                (None, "monthly") => ("Month".into(), "This month".into()),
                (None, "") => ("Limit".into(), "Limit".into()),
                (None, other) => (report::words(other), report::words(other)),
            };
            // A limit of its own for one model.
            let group = short_name(&limit["scope"]["model"]["display_name"]);
            let (label, name) = match &group {
                Some(model) => (format!("{label} {model}"), format!("{name} · {model}")),
                None => (label, name),
            };
            Some(Window { label, name, group, used_percent, window_mins, resets_at: limit["resets_at"].as_str().and_then(report::epoch_ms) })
        })
        .collect();
    if windows.is_empty() {
        return Err("Claude Code reported no limits just now.".into());
    }
    // The shortest first, and the plan's own before a model's.
    windows.sort_by_key(|window| (window.window_mins.unwrap_or(u64::MAX), window.group.is_some()));
    Ok(AgentUsage { plan_label, windows, credits: extra_usage(&limits["extra_usage"]), ..Default::default() })
}

/// What Claude Code's plan has used beside itself this month, where that is switched on.
fn extra_usage(extra: &Value) -> Option<Credits> {
    if extra["is_enabled"] != true {
        return None;
    }
    let unit = 10f64.powi(extra["decimal_places"].as_i64().unwrap_or(2).clamp(0, 6) as i32);
    let amount = |key: &str| extra[key].as_f64().map(|minor| minor / unit);
    let currency = extra["currency"].as_str().map(str::to_uppercase).filter(|code| code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()));
    Some(Credits { used: Some(amount("used_credits")?), limit: amount("monthly_limit"), currency, ..Default::default() })
}

/// Reads Codex's answers to `account/read` and `account/rateLimits/read`.
fn codex_usage(account: &Value, limits: &Value) -> Result<AgentUsage, String> {
    let who = &account["account"];
    let pays = |plan_label: Option<String>| Ok(AgentUsage { status: Standing::NoPlan, plan_label, ..Default::default() });
    match who["type"].as_str() {
        Some(kind) if kind.starts_with("chatgpt") => {}
        Some("apiKey") => return pays(Some("API key".into())),
        Some(_) => return pays(None),
        // Nobody is signed in, which a provider of the user's own does not need.
        None if account["requiresOpenaiAuth"] == false => return pays(None),
        None if account.is_object() => return Ok(AgentUsage { status: Standing::SignedOut, ..Default::default() }),
        None => return Err("Codex did not say who is signed in.".into()),
    }
    let plan = &limits["rateLimits"];
    // `codex::account` gives nothing where Codex could not say. That is not a plan without limits.
    if !plan.is_object() {
        return Err("Codex did not say how much is used.".into());
    }
    let windows = ["primary", "secondary"]
        .iter()
        .filter_map(|which| {
            let window = &plan[*which];
            let window_mins = window["windowDurationMins"].as_u64().filter(|minutes| *minutes > 0);
            Some(Window {
                label: window_mins.map_or_else(|| "Limit".into(), short_length),
                name: report::window_name(window_mins),
                group: None,
                used_percent: percent(window["usedPercent"].as_f64()?),
                window_mins,
                resets_at: window["resetsAt"].as_u64().map(|secs| secs.saturating_mul(1000)),
            })
        })
        .collect();
    let credits = &plan["credits"];
    let balance = credits["balance"].as_str().and_then(|balance| balance.parse::<f64>().ok()).filter(|balance| balance.is_finite()).map(|balance| balance.max(0.0));
    let credits = if credits["unlimited"] == true {
        Some(Credits { unlimited: true, ..Default::default() })
    } else if credits["hasCredits"] == true && balance.is_some() {
        Some(Credits { balance, ..Default::default() })
    } else {
        None
    };
    let plan_label = short_name(&who["planType"]).filter(|plan| plan != "unknown").map(|plan| report::words(&plan));
    Ok(AgentUsage { plan_label, windows, credits, ..Default::default() })
}

/// Turns what `agy usage` says is left, by family of models, into what is used.
fn agy_usage(quotas: &[agy::Quota]) -> AgentUsage {
    let windows = quotas
        .iter()
        .flat_map(|quota| {
            let family = quota.name.replace(" and ", "/");
            [(quota.hours, FIVE_HOURS, quota.hours_resets_at), (quota.week, WEEK, quota.week_resets_at)].into_iter().filter_map(move |(left, minutes, resets_at)| {
                Some(Window {
                    label: format!("{family} {}", short_length(minutes)),
                    name: format!("{} · {}", quota.name, report::window_name(Some(minutes))),
                    group: Some(quota.name.clone()),
                    used_percent: 100 - left?.min(100),
                    window_mins: Some(minutes),
                    resets_at,
                })
            })
        })
        .collect();
    AgentUsage { windows, ..Default::default() }
}

/// What `grok usage` says: one share of the plan, and when it starts again. It does not say how
/// long that is, so the window goes by the plan. Someone on an API key has no plan.
fn grok_usage(said: &grok::Usage) -> Result<AgentUsage, String> {
    let plan_label = said.plan.as_deref().map(report::words);
    let Some(used) = said.used else {
        if said.beyond.as_deref().is_some_and(|mode| mode != "disabled") {
            return Ok(AgentUsage { status: Standing::NoPlan, plan_label, ..Default::default() });
        }
        return Err("Grok Build did not say how much is used.".into());
    };
    let window = Window {
        label: "Plan".into(),
        name: "This period".into(),
        group: None,
        used_percent: used.round().clamp(0.0, 100.0) as u8,
        window_mins: None,
        resets_at: said.resets_at,
    };
    Ok(AgentUsage { plan_label, windows: vec![window], ..Default::default() })
}

/// A Claude Code at work, which can be asked without starting another.
fn claude_at_work<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    let ids: Vec<String> = lock(&app.state::<AppState>().runs).keys().cloned().collect();
    ids.into_iter().find(|id| runner::can_switch(app, id))
}

/// Asks one agent, in a folder that is no project's: none of a project's hooks, servers and
/// settings come into it, and the folder is always there.
fn ask<R: Runtime>(app: &AppHandle<R>, agent: &str) -> Result<AgentUsage, String> {
    let folder = std::env::temp_dir().to_string_lossy().into_owned();
    match agent {
        "claude" => {
            let asked = [json!({ "subtype": "get_usage", "skip_behaviors": true })];
            let put = |thread: Option<&str>| runner::ask(app, thread, &folder, None, None, &asked).pop().unwrap_or_else(|| Err("Claude Code did not answer.".into()));
            // One at work may be too deep in a step to answer. Another is started then.
            let said = claude_at_work(app).and_then(|thread| put(Some(&thread)).ok());
            claude_usage(&said.map_or_else(|| put(None), Ok)?)
        }
        "codex" => {
            let (account, limits) = codex::account(&folder)?;
            codex_usage(&account, &limits)
        }
        agy::ID => Ok(agy_usage(&agy::agy_usage()?)),
        grok::ID => grok_usage(&grok::usage()?),
        _ => Err(UNSAID.into()),
    }
}

/// What each plan said last, at once. Nobody is asked.
#[tauri::command]
pub fn usage_cached<R: Runtime>(app: AppHandle<R>) -> View {
    app.state::<Usage>().view()
}

/// Asks `agents` how much of their plans is used, all at once, and does not wait: each is told of
/// with `ruddy:usage` as it answers. The window names those that are on and signed in. One that is
/// being asked is not asked twice, and without `force` (the user's own Refresh) neither is one that
/// was asked a moment ago. What `forget` names is let go of first: its account changed.
#[tauri::command(async)]
pub fn usage_refresh<R: Runtime>(app: AppHandle<R>, agents: Vec<String>, force: Option<bool>, forget: Option<Vec<String>>) -> View {
    let usage = app.state::<Usage>();
    let forget = forget.unwrap_or_default();
    for agent in &forget {
        usage.forget(agent);
    }
    if !forget.is_empty() {
        usage.save();
    }
    for agent in agents {
        if usage.begin(&agent, force.unwrap_or(false), now_ms()) {
            let app = app.clone();
            thread::spawn(move || {
                app.state::<Usage>().work(&agent, || ask(&app, &agent), |view| {
                    let _ = app.emit_to("main", "ruddy:usage", view);
                });
            });
        }
    }
    usage.view()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};

    fn a_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-usage-{name}-{}", crate::model::new_id()));
        dir.join("usage-cache.json")
    }

    fn gone(file: &std::path::Path) {
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    fn said(used_percent: u8) -> AgentUsage {
        AgentUsage { windows: vec![Window { label: "5h".into(), used_percent, ..Default::default() }], ..Default::default() }
    }

    /// Label, used, length and reset of each window.
    fn rows(usage: &AgentUsage) -> Vec<(&str, u8, Option<u64>, Option<u64>)> {
        usage.windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.window_mins, w.resets_at)).collect()
    }

    #[test]
    fn claude_codes_limits_are_windows_with_the_shortest_first() {
        // The shape Claude Code 2.1.326 answered `get_usage` with, as in `report.rs`.
        let body = json!({
            "session": { "total_cost_usd": 1.5 },
            "subscription_type": "max", "rate_limits_available": true,
            "rate_limits": {
                "limits": [
                    { "kind": "weekly_scoped", "group": "weekly", "percent": 42.6, "resets_at": "2026-12-04T17:00:00+00:00", "scope": { "model": { "id": null, "display_name": "Opus" } } },
                    { "kind": "weekly_all", "group": "weekly", "percent": 27, "resets_at": "2026-12-04T17:00:00.394331+00:00", "scope": null },
                    { "kind": "burst_window", "percent": 1 },
                    { "kind": "monthly", "group": "monthly", "percent": 3 },
                    { "kind": "five_hour", "group": "session", "percent": 140, "resets_at": "soon" },
                    { "kind": "broken" },
                ],
                "extra_usage": { "is_enabled": true, "monthly_limit": 3000, "used_credits": 125, "decimal_places": 2, "currency": "USD" },
            },
        });
        let usage = claude_usage(&body).unwrap();
        assert_eq!((usage.status, usage.plan_label.as_deref()), (Standing::Ok, Some("Max")));
        assert_eq!(rows(&usage), [
            ("5h", 100, Some(300), None),
            ("7d", 27, Some(10_080), Some(1_796_403_600_394)),
            ("7d Opus", 43, Some(10_080), Some(1_796_403_600_000)),
            ("Burst window", 1, None, None),
            ("Month", 3, None, None),
        ]);
        // In full, they are called what `/usage` calls them.
        let names: Vec<&str> = usage.windows.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["5-hour window", "This week", "This week · Opus", "Burst window", "This month"]);
        assert_eq!(usage.windows[2].group.as_deref(), Some("Opus"));
        assert_eq!(usage.credits, Some(Credits { used: Some(1.25), limit: Some(30.0), currency: Some("USD".into()), ..Default::default() }));
        // Nothing of what the thread cost is taken along.
        assert!(!serde_json::to_string(&usage).unwrap().contains("1.5"));
    }

    #[test]
    fn extra_usage_shows_only_where_it_is_on() {
        assert_eq!(extra_usage(&json!({ "is_enabled": false, "used_credits": 125, "monthly_limit": 3000 })), None);
        assert_eq!(extra_usage(&Value::Null), None);
        assert_eq!(extra_usage(&json!({ "is_enabled": true })), None);
        // No most that may be used, and a currency without cents.
        let open = extra_usage(&json!({ "is_enabled": true, "used_credits": 900, "monthly_limit": null, "decimal_places": 0, "currency": "jpy" })).unwrap();
        assert_eq!((open.used, open.limit, open.currency.as_deref()), (Some(900.0), None, Some("JPY")));
        assert_eq!(extra_usage(&json!({ "is_enabled": true, "used_credits": 1, "currency": "a@b.c" })).unwrap().currency, None);
    }

    #[test]
    fn claude_code_without_a_plan_is_not_one_that_could_not_say() {
        let key = claude_usage(&json!({ "subscription_type": null, "rate_limits_available": false, "rate_limits": null })).unwrap();
        assert_eq!((key.status, key.windows.len(), key.credits), (Standing::NoPlan, 0, None));
        // With a plan, no limits is no answer: what was said before stays.
        for body in [json!({ "rate_limits_available": true, "rate_limits": null }), json!({ "rate_limits": { "limits": [] } }), json!({})] {
            assert_eq!(claude_usage(&body), Err("Claude Code reported no limits just now.".into()));
        }
    }

    #[test]
    fn codexs_windows_and_credits_are_read() {
        let account = json!({ "account": { "type": "chatgpt", "email": "someone@example.com", "planType": "pro" }, "requiresOpenaiAuth": true });
        let limits = json!({ "rateLimits": {
            "primary": { "usedPercent": 9, "windowDurationMins": 300, "resetsAt": 1_796_256_554u64 },
            "secondary": { "usedPercent": 48.4, "windowDurationMins": 10080, "resetsAt": null },
            "credits": { "hasCredits": true, "unlimited": false, "balance": "62500.0000000000" },
        } });
        let usage = codex_usage(&account, &limits).unwrap();
        assert_eq!((usage.status, usage.plan_label.as_deref()), (Standing::Ok, Some("Pro")));
        assert_eq!(rows(&usage), [("5h", 9, Some(300), Some(1_796_256_554_000)), ("7d", 48, Some(10_080), None)]);
        assert_eq!(usage.credits, Some(Credits { balance: Some(62_500.0), ..Default::default() }));
        assert!(!serde_json::to_string(&usage).unwrap().contains("someone"));

        // A window of another length, one with none, and credits without end.
        let other = codex_usage(&account, &json!({ "rateLimits": { "primary": { "usedPercent": 1, "windowDurationMins": 4320 }, "secondary": { "usedPercent": 2 }, "credits": { "unlimited": true } } })).unwrap();
        assert_eq!(rows(&other), [("3d", 1, Some(4320), None), ("Limit", 2, None, None)]);
        assert!(other.credits.unwrap().unlimited);
        // None at all is an answer too.
        let bare = codex_usage(&account, &json!({ "rateLimits": { "primary": null, "secondary": null, "credits": null } })).unwrap();
        assert_eq!((bare.status, bare.windows.len(), bare.credits), (Standing::Ok, 0, None));
    }

    #[test]
    fn codex_on_a_key_has_no_plan_and_one_that_could_not_say_is_an_error() {
        let key = codex_usage(&json!({ "account": { "type": "apiKey" } }), &Value::Null).unwrap();
        assert_eq!((key.status, key.plan_label.as_deref()), (Standing::NoPlan, Some("API key")));
        assert_eq!(codex_usage(&json!({ "account": { "type": "amazonBedrock" } }), &Value::Null).unwrap().status, Standing::NoPlan);
        assert_eq!(codex_usage(&json!({ "account": null, "requiresOpenaiAuth": false }), &Value::Null).unwrap().status, Standing::NoPlan);
        assert_eq!(codex_usage(&json!({ "account": null, "requiresOpenaiAuth": true }), &Value::Null).unwrap().status, Standing::SignedOut);
        assert!(codex_usage(&Value::Null, &Value::Null).is_err());
        // `codex::account` gives null where the limits could not be read.
        assert_eq!(codex_usage(&json!({ "account": { "type": "chatgpt", "planType": "plus" } }), &Value::Null), Err("Codex did not say how much is used.".into()));
    }

    #[test]
    fn what_antigravity_says_is_left_is_turned_into_what_is_used() {
        let quotas = [
            agy::Quota { name: "Gemini".into(), week: Some(74), hours: Some(88), week_resets_at: Some(2), hours_resets_at: Some(1) },
            agy::Quota { name: "Claude and GPT".into(), week: Some(100), hours: None, week_resets_at: None, hours_resets_at: None },
            agy::Quota { name: "Other".into(), week: Some(0), hours: Some(120), ..Default::default() },
        ];
        let usage = agy_usage(&quotas);
        assert_eq!(rows(&usage), [
            ("Gemini 5h", 12, Some(300), Some(1)),
            ("Gemini 7d", 26, Some(10_080), Some(2)),
            ("Claude/GPT 7d", 0, Some(10_080), None),
            ("Other 5h", 0, Some(300), None),
            ("Other 7d", 100, Some(10_080), None),
        ]);
        assert_eq!((usage.windows[2].name.as_str(), usage.windows[2].group.as_deref()), ("Claude and GPT · This week", Some("Claude and GPT")));
    }

    #[test]
    fn grok_s_one_share_of_the_plan_is_one_window() {
        let said = grok::Usage { plan: Some("SuperGrok".into()), used: Some(58.5), resets_at: Some(9), beyond: Some("disabled".into()) };
        let usage = grok_usage(&said).unwrap();
        assert_eq!((usage.status, usage.plan_label.as_deref()), (Standing::Ok, Some("SuperGrok")));
        assert_eq!(rows(&usage), [("Plan", 59, None, Some(9))]);
        assert_eq!(grok_usage(&grok::Usage { used: Some(130.0), ..said.clone() }).unwrap().windows[0].used_percent, 100);
        // Paid for as it is used, or nothing said at all.
        assert_eq!(grok_usage(&grok::Usage { used: None, beyond: Some("enabled".into()), ..said.clone() }).unwrap().status, Standing::NoPlan);
        assert!(grok_usage(&grok::Usage { used: None, ..said }).is_err());
    }

    #[test]
    fn an_error_keeps_nothing_private() {
        for (why, shown) in [
            ("Claude Code did not answer in time.", "Claude Code did not answer in time."),
            ("You've hit your limit (429)", "You've hit your limit (429)"),
            ("failed for bob@example.com today", "failed for [hidden] today"),
            ("could not read /Users/bob smith/.claude/x.json now", "could not read …"),
            (r"could not open C:\Users\bob smith\auth", "could not open …"),
            ("no ~/.codex/auth.json", "no …"),
            ("GET https://api.test/v1?key=abc failed", "GET [address] failed"),
            ("Authorization: Bearer abc.def refused", "Authorization: Bearer [hidden] refused"),
            ("/Users/bob/bin/claude", UNSAID),
            ("  ", UNSAID),
        ] {
            assert_eq!(plain_words(why), shown);
        }
        assert!(plain_words(&"x ".repeat(900)).chars().count() <= SAID + 1);
        assert_eq!(short_name(&json!("bob@example.com")), None);
        assert_eq!(short_name(&json!(" ")), None);
    }

    #[test]
    fn what_was_said_is_there_after_a_restart_and_nothing_private_is_in_the_file() {
        let file = a_file("kept");
        let usage = Usage::at(file.clone());
        assert_eq!(usage.view(), View::default());
        let account = json!({ "account": { "type": "chatgpt", "email": "bob@example.com", "planType": "plus" } });
        let limits = json!({ "rateLimits": { "primary": { "usedPercent": 44, "windowDurationMins": 300, "resetsAt": 1_796_256_554u64 }, "credits": { "hasCredits": true, "balance": "12.5" } } });
        assert!(usage.begin("codex", true, 1000));
        usage.finish("codex", codex_usage(&account, &limits), 2000);
        assert!(usage.begin("claude", true, 1000));
        usage.finish("claude", Err("/Users/bob/.claude/.credentials.json: sk-ant-abc123456 of bob@example.com".into()), 2000);
        usage.save();

        let text = fs::read_to_string(&file).unwrap();
        for private in ["bob", "@", "sk-ant", "/Users", ".credentials"] {
            assert!(!text.contains(private), "{private} is in {text}");
        }
        let back = Usage::at(file.clone());
        assert_eq!(back.view().agents, usage.view().agents);
        assert_eq!(back.view().agents[1].fetched_at, Some(2000));
        // What was fetched a moment before the restart is not asked for again by itself.
        assert!(!back.begin("codex", false, 3000));
        assert!(back.begin("codex", false, 2000 + COOLDOWN));
        // Nothing but the file is left behind.
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        gone(&file);
    }

    #[test]
    fn a_torn_file_another_version_and_agents_without_a_plan_are_not_read() {
        let file = a_file("torn");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let read = |text: &str| {
            fs::write(&file, text).unwrap();
            Usage::at(file.clone()).view().agents.iter().map(|agent| agent.agent_id.clone()).collect::<Vec<_>>()
        };
        assert!(read("{ \"v\": 1, \"age").is_empty());
        assert!(read(r#"{ "v": 2, "agents": [{ "agentId": "claude" }] }"#).is_empty());
        // One that cannot be read does not take the others with it.
        assert_eq!(read(r#"{ "v": 1, "agents": [{ "agentId": "pi" }, { "agentId": "claude", "windows": 3 }, { "agentId": "codex" }] }"#), ["codex"]);
        gone(&file);
    }

    #[test]
    fn an_agent_is_asked_once_at_a_time_and_left_alone_for_a_while() {
        let file = a_file("cooldown");
        let usage = Usage::at(file.clone());
        let now = 1_000_000;
        assert!(usage.begin("claude", false, now));
        assert_eq!(usage.view().asking, ["claude"]);
        // Being asked, it is not asked again, not even by hand.
        assert!(!usage.begin("claude", false, now));
        assert!(!usage.begin("claude", true, now));
        // Another agent does not wait for it.
        assert!(usage.begin("codex", false, now));
        assert!(!usage.finish("claude", Ok(said(38)), now + 10));
        assert_eq!(usage.view().asking, ["codex"]);
        assert!(!usage.begin("claude", false, now + COOLDOWN - 1));
        assert!(usage.begin("claude", true, now + 20), "Refresh asks at once");
        // One that failed is left alone as well.
        usage.finish("claude", Err("no".into()), now + 30);
        assert!(!usage.begin("claude", false, now + 20 + COOLDOWN - 1));
        assert!(usage.begin("claude", false, now + 20 + COOLDOWN));
        usage.finish("claude", Ok(said(40)), now + 20 + COOLDOWN);
        // The clock was put back.
        assert!(usage.begin("claude", false, now));
        // The harness and Pi have no plan, and nothing is started for them.
        for other in ["dsh", "pi", "", "nope"] {
            assert!(!usage.begin(other, true, now));
        }
        gone(&file);
    }

    #[test]
    fn a_failure_keeps_what_was_said_before_with_its_time() {
        let file = a_file("stale");
        let usage = Usage::at(file.clone());
        usage.begin("agy", true, 1);
        usage.finish("agy", Err("Antigravity did not say what is left.".into()), 2);
        let first = usage.view().agents.remove(0);
        assert_eq!((first.status, first.windows.len(), first.fetched_at), (Standing::Error, 0, None));
        usage.begin("agy", true, 3);
        usage.finish("agy", Ok(said(61)), 4);
        assert_eq!(usage.view().agents[0].error, None);
        usage.begin("agy", true, 5);
        usage.finish("agy", Err("Antigravity did not say what is left.".into()), 6);
        let stale = usage.view().agents.remove(0);
        assert_eq!((stale.status, stale.windows[0].used_percent, stale.fetched_at), (Standing::Error, 61, Some(4)));
        assert_eq!(stale.error.as_deref(), Some("Antigravity did not say what is left."));
        gone(&file);
    }

    #[test]
    fn an_answer_for_the_account_before_is_let_go() {
        let file = a_file("account");
        let usage = Usage::at(file.clone());
        usage.begin("claude", true, 1);
        usage.finish("claude", Ok(said(92)), 2);
        // Asked again, then signed out: the answer on its way is of nobody that is here.
        assert!(usage.begin("claude", true, 3));
        usage.forget("claude");
        assert!(usage.view().agents.is_empty());
        assert!(!usage.finish("claude", Ok(said(92)), 4));
        assert_eq!((usage.view().agents.len(), usage.view().asking.len()), (0, 0));
        // Signed in as someone else while it answers: one process at a time, and the second answer counts.
        assert!(usage.begin("claude", false, 5));
        usage.forget("claude");
        assert!(!usage.begin("claude", true, 6));
        assert!(usage.finish("claude", Ok(said(92)), 7), "it is asked once more");
        assert_eq!((usage.view().agents.len(), usage.view().asking), (0, vec!["claude".to_string()]));
        assert!(!usage.finish("claude", Ok(said(5)), 8));
        assert_eq!(usage.view().agents[0].windows[0].used_percent, 5);
        gone(&file);
    }

    #[test]
    fn a_fast_agent_is_told_of_while_a_slow_one_is_still_asked() {
        let file = a_file("stream");
        let usage = Arc::new(Usage::at(file.clone()));
        let (told, views) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let asked = Arc::new(AtomicUsize::new(0));
        // Refresh pressed five times before either has answered: each is still asked once.
        let begun: Vec<&str> = (0..5).flat_map(|_| ["claude", "codex"]).filter(|agent| usage.begin(agent, true, now_ms())).collect();
        assert_eq!(begun, ["claude", "codex"]);
        let mut at_work = Vec::new();
        for agent in begun {
            let (usage, told, wait, asked) = (usage.clone(), told.clone(), wait.clone(), asked.clone());
            at_work.push(thread::spawn(move || {
                let ask = || {
                    asked.fetch_add(1, Ordering::SeqCst);
                    if agent == "codex" {
                        lock(&wait).recv().unwrap();
                    }
                    Ok(said(7))
                };
                usage.work(agent, ask, |view| told.send(view).unwrap());
            }));
        }
        let first = views.recv().unwrap();
        assert_eq!((first.agents.len(), first.agents[0].agent_id.as_str(), first.asking.clone()), (1, "claude", vec!["codex".to_string()]));
        go.send(()).unwrap();
        let second = views.recv().unwrap();
        assert!(second.seq > first.seq);
        assert_eq!((second.agents.len(), second.asking.len()), (2, 0));
        at_work.into_iter().for_each(|one| one.join().unwrap());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // Both are in the file, whichever wrote last.
        assert_eq!(Usage::at(file.clone()).view().agents.len(), 2);
        gone(&file);
    }

    #[test]
    fn a_question_that_breaks_does_not_leave_the_window_waiting() {
        let file = a_file("panic");
        let usage = Usage::at(file.clone());
        assert!(usage.begin("codex", true, 1));
        usage.work("codex", || panic!("a shape nobody thought of"), |view| assert!(view.asking.is_empty()));
        assert_eq!(usage.view().agents[0].error.as_deref(), Some(UNSAID));
        gone(&file);
    }

    #[test]
    fn the_window_gets_the_names_it_reads() {
        let view = View { seq: 1, agents: vec![AgentUsage { agent_id: "claude".into(), status: Standing::NoPlan, ..said(3) }], asking: vec!["codex".into()] };
        assert_eq!(serde_json::to_value(view).unwrap(), json!({
            "seq": 1, "asking": ["codex"],
            "agents": [{
                "agentId": "claude", "status": "no_plan", "planLabel": null, "credits": null, "fetchedAt": null, "error": null,
                "windows": [{ "label": "5h", "name": "", "group": null, "usedPercent": 3, "windowMins": null, "resetsAt": null }],
            }],
        }));
    }

    /// Asks the agents on this machine, signed in as the user. No turn is started, no model is
    /// called and none of the plan is used. Only what would be kept is printed:
    ///
    ///     cargo test --lib -- --ignored --nocapture the_real_agents_say_how_much_is_used
    #[test]
    #[ignore = "asks the real agents"]
    fn the_real_agents_say_how_much_is_used() {
        let (app, root) = crate::e2e::app_with_a_project();
        thread::scope(|scope| {
            for agent in PLANS {
                let app = &app;
                scope.spawn(move || {
                    let begun = std::time::Instant::now();
                    let said = ask(app, agent).map_err(|why| plain_words(&why));
                    println!("{agent} in {:?}: {said:#?}", begun.elapsed());
                });
            }
        });
        let _ = fs::remove_dir_all(root);
    }
}
