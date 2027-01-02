//! How full a thread's context is: the count behind the ring in the box.
//!
//! Each agent says it as it works, and its runner keeps the last count with the thread
//! (`Thread::tokens`), measured the way the agent's own window measures it: Claude Code in
//! each reply's usage and the turn's result (`runner.rs`), Codex after every reply
//! (`codex.rs`), Grok Build with the end of each turn (`grok.rs`), DeepSeek Harness after every
//! reply (`dsh.rs`), Pi at each reply and at the end of a turn (`pi.rs`).
//!
//! A thread from before Ruddy kept count gets one from the agent's own record of the session
//! when Ruddy starts (`backfill`): Claude Code's and Pi's session files, Codex's rollout.
//! Nothing is sent to a model. Where the record cannot say it, Claude Code is asked the way
//! Status asks it, which costs nothing either. The harness's record is read at the end of
//! each of its turns (`dsh/record.rs`), for where it compacts and whether it did.
//!
//! Each agent compacts the conversation by itself. Ruddy shows where, and says in the thread when
//! it happened. Ruddy asks for it in one case only: the user had Grok Build compact sooner than it
//! does by itself, and a process that is signed in takes no such point (`grok::Run::makes_room`).
//!
//! Where Claude Code compacts is Claude Code's to say, and it can move: a window set with
//! `/autocompact` (saved per model in its settings), or a smaller one it picks for the model on
//! "auto" (2.1.334 picks 400k for 1M models on some accounts). So its runner asks it at the end
//! of every turn, which costs nothing, and the window it names is the one the ring measures
//! against, as in Claude's own app (`claude_said`). The model's window from a run's start or
//! result never widens it (`claude_window_known`).

use crate::sys::RealPath;
use crate::model::{Thread, Tokens};
use crate::{pi, runner, update_thread, AppState};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, Runtime};

/// What Claude Code keeps free below the model's window: it compacts once the rest is used.
pub const CLAUDE_BUFFER: u64 = 33_000;

/// What Pi keeps free unless its settings say otherwise: it compacts once the rest is used.
pub const PI_RESERVE: u64 = 16_384;

/// How full the context is, by Claude Code's own measure (its status line's `used_percentage`):
/// all the last request read, from the cache or not. What it wrote is not counted.
pub fn claude_used(usage: &Value) -> Option<u64> {
    let read: u64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .filter_map(|part| usage[*part].as_u64())
        .sum();
    (read > 0).then_some(read)
}

/// Where Claude Code compacts by itself, when it has not said: its buffer below the window.
pub fn claude_compacts_at(window: u64) -> Option<u64> {
    window.checked_sub(CLAUDE_BUFFER).filter(|at| *at > 0)
}

/// Where Codex compacts by itself. The window it reports is 95% of the model's own, and it
/// compacts at 90% of the model's own: 244.8k of a 258.4k window.
pub fn codex_compacts_at(window: u64) -> u64 {
    (window as f64 / 0.95 * 0.9).round() as u64
}

/// How full the context is, by Pi's own measure (`calculateContextTokens`): all of the last reply.
pub fn pi_used(usage: &Value) -> Option<u64> {
    let total = usage["totalTokens"].as_u64().filter(|total| *total > 0).unwrap_or_else(|| {
        ["input", "output", "cacheRead", "cacheWrite"].iter().filter_map(|part| usage[*part].as_u64()).sum()
    });
    (total > 0).then_some(total)
}

/// Where Pi compacts by itself: once only `reserve` tokens are left.
pub fn pi_compacts_at(window: u64, reserve: u64) -> Option<u64> {
    window.checked_sub(reserve).filter(|at| *at > 0)
}

/// What Pi keeps free before it compacts, on a model (`provider/id`), with its own folder at
/// `home`: its settings for the project laid over the user's, as Pi lays them. Pi reads the
/// project's only when it trusts the project.
pub fn pi_reserve(cwd: &str, home: Option<&Path>, model: Option<&str>) -> u64 {
    let mut files = Vec::new();
    if let Some(home) = home {
        if pi_trusts(Path::new(cwd), home) {
            files.push(Path::new(cwd).join(".pi").join("settings.json"));
        }
        files.push(home.join("settings.json"));
    }
    pi_reserve_in(&files, model)
}

/// Whether Pi trusts the project in `cwd`, and so reads its settings: by its `trust.json`,
/// where the nearest folder named decides, or else by the user's `defaultProjectTrust`. A run
/// of Ruddy's has no one Pi could ask, so Pi takes any other project as one it does not trust.
fn pi_trusts(cwd: &Path, home: &Path) -> bool {
    let read = |name: &str| std::fs::read_to_string(home.join(name)).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
    let decided = read("trust.json");
    let place = cwd.real_path().unwrap_or_else(|_| cwd.to_path_buf());
    let nearest = place.ancestors().find_map(|folder| decided.get(folder.to_string_lossy().as_ref()).and_then(Value::as_bool));
    nearest.unwrap_or_else(|| read("settings.json")["defaultProjectTrust"] == "always")
}

/// As Pi reads it (`getCompactionReserveTokens`), from settings files that come first where they
/// say the same: the model's own entry, then the plain setting, then Pi's default.
fn pi_reserve_in(files: &[PathBuf], model: Option<&str>) -> u64 {
    let said: Vec<Value> = files
        .iter()
        .filter_map(|path| serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok())
        .map(|settings| settings["compaction"].clone())
        .collect();
    let own = model.and_then(|model| said.iter().find_map(|compaction| compaction["modelOverrides"][model]["reserveTokens"].as_u64()));
    own.or_else(|| said.iter().find_map(|compaction| compaction["reserveTokens"].as_u64())).unwrap_or(PI_RESERVE)
}

/// How much of its window DeepSeek Harness fills before it compacts by itself
/// (`compaction-basic`'s `thresholdRatio`).
pub const DSH_SHARE: f64 = 0.8;

/// What the harness keeps free beside what a reply may write (`compaction-basic`'s `headroomTokens`).
pub const DSH_HEADROOM: u64 = 65_536;

/// Where DeepSeek Harness compacts by itself: at a share of the window, or sooner when what a
/// reply may write (`reserve`) and its headroom would not fit above that. 727,040 of a
/// 1,048,576 window for its DeepSeek models, which may write 256,000.
pub fn dsh_compacts_at(window: u64, reserve: u64) -> Option<u64> {
    let budget = window.checked_sub(reserve)?.checked_sub(DSH_HEADROOM)?;
    let at = ((window as f64 * DSH_SHARE).floor() as u64).min(budget);
    (at > 0).then_some(at)
}

/// The setting `agy acp` reads, per session, for where it compacts: tokens (`400000`), with K
/// or M (`400K`, `0.5M`), or a share of the model's window (`80%`).
pub const AGY_OVERRIDE_ENV: &str = "AGY_CLI_AUTO_COMPACT_OVERRIDE";

/// Where Antigravity compacts on a model when the user picked nothing. On its Gemini and
/// Orchestrator models, where it compacts by itself, as its own `/context` says (agy 1.6.1):
/// 512.0k. On Claude it would compact at 840.0k by itself; Ruddy has it compact at 400k
/// instead, Claude Code's own auto for 1M models, by starting it with
/// `AGY_CLI_AUTO_COMPACT_OVERRIDE` (`agy_spawn_override`). Its `usage_update` names the
/// model's whole window instead (1,048,576 or 1,000,000), whatever the ceiling is.
pub const AGY_GEMINI_COMPACTS_AT: u64 = 512_000;
pub const AGY_CLAUDE_COMPACTS_AT: u64 = 400_000;

/// The smallest window the Context card lets the user pick for Antigravity, and the room it
/// must leave above what is in use already.
pub const AGY_SMALLEST: u64 = 100_000;
pub const AGY_ROOM: u64 = 50_000;

/// Where Antigravity compacts by itself on a model whose whole window is `raw_window`. `None`
/// for a model Ruddy does not know.
pub fn agy_default_compacts_at(model: Option<&str>, raw_window: u64) -> Option<u64> {
    if raw_window == 0 {
        return None;
    }
    let model = model?;
    if model.starts_with("gemini-") {
        Some(AGY_GEMINI_COMPACTS_AT.min(raw_window))
    } else if model.starts_with("claude-") {
        Some(AGY_CLAUDE_COMPACTS_AT.min(raw_window))
    } else {
        None
    }
}

/// What `agy acp` is started with as `AGY_CLI_AUTO_COMPACT_OVERRIDE` on a model: the user's
/// pick on the Context card; nothing when Ruddy has the setting from its own environment, which
/// the process then has as it is; on Claude, 400k, as Claude Code's auto, in place of the 840k
/// Antigravity would pick; nothing on its other models, where it compacts at 512k by itself.
pub fn agy_spawn_override(model: Option<&str>, saved: Option<u64>, env_override: Option<&str>) -> Option<u64> {
    if saved.is_some() {
        return saved;
    }
    if env_override.is_some() {
        return None;
    }
    model.filter(|model| model.starts_with("claude-")).map(|_| AGY_CLAUDE_COMPACTS_AT)
}

/// The model's whole window in Antigravity: what it said, when that is the whole of it (a
/// thread keeps the smaller ceiling it compacts at), or else the model's own.
pub fn agy_raw_window(model: Option<&str>, seen: Option<u64>) -> Option<u64> {
    if let Some(seen) = seen.filter(|seen| *seen >= 1_000_000) {
        return Some(seen);
    }
    match model {
        Some(model) if model.starts_with("gemini-") => Some(1_048_576),
        Some(model) if model.starts_with("claude-") => Some(1_000_000),
        _ => seen.filter(|seen| *seen > 0),
    }
}

/// Reads `AGY_CLI_AUTO_COMPACT_OVERRIDE` as Antigravity does: tokens, K or M with or without a
/// decimal, or a share of the model's window. Never more than the window; `None` for anything else.
pub fn parse_agy_override(text: &str, raw_window: u64) -> Option<u64> {
    let text = text.trim();
    if raw_window == 0 || text.is_empty() {
        return None;
    }
    let number = |digits: &str| -> Option<f64> {
        let digits = digits.trim();
        let plain = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.') && digits.matches('.').count() <= 1 && digits != ".";
        plain.then(|| digits.parse::<f64>().ok()).flatten()
    };
    let tokens = if let Some(share) = text.strip_suffix('%') {
        let share = number(share).filter(|share| *share > 0.0 && *share <= 100.0)?;
        (raw_window as f64 * share / 100.0).round()
    } else if let Some(thousands) = text.strip_suffix(['k', 'K']) {
        (number(thousands)? * 1_000.0).round()
    } else if let Some(millions) = text.strip_suffix(['m', 'M']) {
        (number(millions)? * 1_000_000.0).round()
    } else if text.chars().all(|c| c.is_ascii_digit()) {
        text.parse::<u64>().ok()? as f64
    } else {
        return None;
    };
    (tokens >= 1.0).then(|| (tokens as u64).min(raw_window))
}

/// The window Antigravity measures a thread against, where it compacts in it, and who chose
/// that: the user on the Context card (`settings`), Ruddy's own setting (`env`), the model's
/// own (`model-default`), or nothing Ruddy knows (`unknown-model`, the whole window).
pub fn agy_resolve(model: Option<&str>, raw_window: u64, saved: Option<u64>, env_override: Option<&str>) -> (u64, Option<u64>, &'static str) {
    if let Some(saved) = saved.filter(|saved| *saved > 0) {
        let at = saved.min(raw_window);
        return (at, Some(at), "settings");
    }
    if let Some(at) = env_override.and_then(|text| parse_agy_override(text, raw_window)) {
        return (at, Some(at), "env");
    }
    match agy_default_compacts_at(model, raw_window) {
        Some(at) => (at, Some(at), "model-default"),
        None => (raw_window, None, "unknown-model"),
    }
}

/// `AGY_CLI_AUTO_COMPACT_OVERRIDE` as Ruddy was started with it: every `agy` it starts has it too.
pub fn agy_env_override() -> Option<String> {
    std::env::var(AGY_OVERRIDE_ENV).ok().filter(|text| !text.trim().is_empty())
}

/// An Antigravity thread's window and where it compacts, from what it last said and the user's
/// picks by model. `None` before it has said how big its window is, on a model Ruddy does not know.
pub fn agy_figures(thread: &Thread, saved: &BTreeMap<String, u64>, env_override: Option<&str>) -> Option<(Tokens, &'static str)> {
    let count = thread.tokens.as_ref()?;
    let model = thread.model.as_deref();
    let raw = agy_raw_window(model, count.window)?;
    let (window, compacts_at, source) = agy_resolve(model, raw, model.and_then(|model| saved.get(model)).copied(), env_override);
    Some((Tokens { window: Some(window), compacts_at, ..count.clone() }, source))
}

/// Whether the user may have Antigravity compact at `value` on a model whose whole window is
/// `raw_window`, with `used` of it in use: not below 100k, not past the window, and with room
/// left above what is in use.
pub fn agy_pick_ok(value: u64, raw_window: u64, used: u64) -> Result<(), String> {
    if value < AGY_SMALLEST || value > raw_window {
        return Err(format!("Pick between {} and {} tokens.", runner::tokens(AGY_SMALLEST), runner::tokens(raw_window)));
    }
    if used > 0 && used >= value.saturating_sub(AGY_ROOM) {
        return Err(format!("{} tokens are in use already: pick a larger window, or compact first.", runner::tokens(used)));
    }
    Ok(())
}

/// Where Codex compacts, when its `config.toml` says (`model_auto_compact_token_limit`, at its
/// top level): in `$CODEX_HOME`, or else `~/.codex`.
pub fn codex_config_compact_limit() -> Option<u64> {
    let dir = std::env::var_os("CODEX_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".codex")))?;
    codex_config_compact_limit_in(&dir.join("config.toml"))
}

/// As `codex_config_compact_limit`, from the file at `path`. Only a whole number before the
/// first `[section]` counts: a limit under a profile is that profile's.
pub fn codex_config_compact_limit_in(path: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            return None;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.trim().trim_matches(['"', '\'']) != "model_auto_compact_token_limit" {
            continue;
        }
        let value = value.trim();
        let digits = value.strip_prefix('+').unwrap_or(value);
        let plain = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '_') && !digits.starts_with('_') && !digits.ends_with('_');
        return plain.then(|| digits.replace('_', "").parse::<u64>().ok()).flatten().filter(|limit| *limit > 0);
    }
    None
}

/// Where Codex compacts in a window it said (`modelContextWindow`), and who chose that: the
/// user on the Context card (`settings`, never past Codex's own 90%), its `config.toml` (`env`,
/// which Ruddy leaves alone), or Codex itself (`model-default`).
pub fn codex_resolve(window: u64, saved: Option<u64>, config_limit: Option<u64>) -> (Option<u64>, &'static str) {
    if window == 0 {
        return (None, "unknown-model");
    }
    let own = codex_compacts_at(window);
    if let Some(saved) = saved.filter(|saved| *saved > 0) {
        return (Some(saved.min(own)), "settings");
    }
    if let Some(limit) = config_limit.filter(|limit| *limit > 0) {
        return (Some(limit.min(window)), "env");
    }
    (Some(own), "model-default")
}

/// The share of a model's window, in percent, that Grok compacts at by itself.
pub const GROK_SHARE: u64 = 85;

/// The environment variable Grok reads that share from. It goes before its settings, and is the one
/// way to say it for a single process: what `GROK_CONFIG` holds for it is not read (2.0.31).
pub const GROK_PERCENT_ENV: &str = "GROK_AUTO_COMPACT_THRESHOLD_PERCENT";

fn a_percent(said: &str) -> Option<u64> {
    said.trim().parse::<u64>().ok().filter(|percent| (1..=100).contains(percent))
}

/// The share the user had Grok compact at on a model, outside Ruddy: the environment Ruddy was
/// started with, or Grok's `config.toml`. None where neither says.
pub fn grok_config_percent(model: Option<&str>) -> Option<u64> {
    if let Some(percent) = std::env::var(GROK_PERCENT_ENV).ok().as_deref().and_then(a_percent) {
        return Some(percent);
    }
    let folder = std::env::var_os("GROK_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".grok")))?;
    grok_config_percent_in(&folder.join("config.toml"), model)
}

/// `auto_compact_threshold_percent` in Grok's settings: the model's own (`[model."grok-4.7"]`), or
/// the one for every session (`[session]`). Only these lines are read.
pub fn grok_config_percent_in(path: &Path, model: Option<&str>) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    let plain = |word: &str| word.trim().trim_matches(['"', '\'']).to_string();
    let (mut own, mut every, mut table) = (None, None, (String::new(), String::new()));
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            // A model's name has dots of its own, so only the first one parts the two.
            let (first, rest) = name.split_once('.').unwrap_or((name, ""));
            table = (plain(first), plain(rest));
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if plain(key) != "auto_compact_threshold_percent" {
            continue;
        }
        match (table.0.as_str(), table.1.as_str()) {
            ("session", "") => every = a_percent(value),
            ("model", name) if model == Some(name) => own = a_percent(value),
            _ => {}
        }
    }
    own.or(every)
}

/// The share of a window a point to compact at is, for Grok, which takes only a share: never more
/// than the point.
pub fn grok_percent(pick: u64, window: u64) -> Option<u64> {
    (window > 0 && pick > 0).then(|| (u128::from(pick) * 100 / u128::from(window)).clamp(1, 100) as u64)
}

/// Where Grok compacts by itself in a window.
fn grok_compacts_at(window: u64) -> u64 {
    (u128::from(window) * u128::from(GROK_SHARE) / 100) as u64
}

/// Where Grok compacts in a window it said, and who chose that: the user on the Context card
/// (`settings`, never past Grok's own share), the user's settings for Grok (`env`, which Ruddy
/// leaves alone), or Grok itself (`model-default`).
pub fn grok_resolve(window: u64, saved: Option<u64>, percent: Option<u64>) -> (Option<u64>, &'static str) {
    if window == 0 {
        return (None, "unknown-model");
    }
    let own = grok_compacts_at(window);
    if let Some(saved) = saved.filter(|saved| *saved > 0) {
        return (Some(saved.min(own)), "settings");
    }
    if let Some(percent) = percent {
        return (Some((u128::from(window) * u128::from(percent.min(100)) / 100) as u64), "env");
    }
    (Some(own), "model-default")
}

/// A Grok thread's count with where Grok compacts in it, who chose that, and the points the card
/// offers. `percent` is the share the user's own settings for Grok say, if they do.
pub fn grok_figures(thread: &Thread, saved: &BTreeMap<String, u64>, percent: Option<u64>) -> Option<Figures> {
    let count = thread.tokens.as_ref()?;
    let window = count.window.filter(|window| *window > 0)?;
    let (compacts_at, source) = grok_resolve(window, thread.model.as_deref().and_then(|model| saved.get(model)).copied(), percent);
    let source = if thread.model.is_none() && source != "env" { "unknown-model" } else { source };
    let sizes = compact_sizes(window, grok_compacts_at(window));
    Some(Figures { compacts_at, source: Some(source.into()), sizes, ..Figures::of(count) })
}

/// Whether the user may have Grok compact at `value` in a window it said, with `used` of it in
/// use: no later than Grok compacts by itself.
pub fn grok_pick_ok(value: u64, window: u64, used: u64) -> Result<(), String> {
    compact_pick_ok(value, smallest_compact(window), grok_compacts_at(window), used, compact_room(window))
}

/// The smallest point the card lets the user have Codex, Grok or Pi compact at, on a window: 100k,
/// or 64k on a model whose window is under 200k.
pub fn smallest_compact(window: u64) -> u64 {
    if window >= 200_000 { 100_000 } else { 64_000 }
}

/// The room a point to compact at must leave above what is in use: 50k, or 32k on a window under 150k.
pub fn compact_room(window: u64) -> u64 {
    if window < 150_000 { 32_000 } else { AGY_ROOM }
}

/// Checks a point to compact at against the smallest, the largest and what is in use.
fn compact_pick_ok(value: u64, smallest: u64, largest: u64, used: u64, room: u64) -> Result<(), String> {
    if largest < smallest {
        return Err("This model's window is too small to pick where it compacts.".into());
    }
    if value < smallest || value > largest {
        return Err(format!("Pick between {} and {} tokens.", runner::tokens(smallest), runner::tokens(largest)));
    }
    if used > 0 && used >= value.saturating_sub(room) {
        return Err(format!("{} tokens are in use already: pick a larger point, or compact first.", runner::tokens(used)));
    }
    Ok(())
}

/// Whether the user may have Codex compact at `value` in a window it said, with `used` of it in
/// use: no later than Codex compacts by itself, which only a larger window would move.
pub fn codex_pick_ok(value: u64, window: u64, used: u64) -> Result<(), String> {
    compact_pick_ok(value, smallest_compact(window), codex_compacts_at(window), used, compact_room(window))
}

/// Whether the user may have Pi compact at `value` in the model's window, with `used` of it in
/// use: Pi keeps at least its own 16,384 free.
pub fn pi_pick_ok(value: u64, window: u64, used: u64) -> Result<(), String> {
    let largest = window.checked_sub(PI_RESERVE).ok_or("This model's window is too small to pick where it compacts.")?;
    compact_pick_ok(value, smallest_compact(window), largest, used, compact_room(window))
}

/// Round sizes the card may offer for Codex, Grok and Pi; the second kind go first when there are too many.
const COMPACT_SIZES: [u64; 8] = [800_000, 600_000, 400_000, 300_000, 200_000, 150_000, 100_000, 64_000];
const IN_BETWEEN: [u64; 3] = [300_000, 150_000, 64_000];

/// The sizes the card offers for where Codex, Grok or Pi compacts, below where it does by itself
/// (`own`): at most four, not below the smallest the window allows.
pub fn compact_sizes(window: u64, own: u64) -> Vec<u64> {
    let smallest = smallest_compact(window);
    let mut sizes: Vec<u64> = COMPACT_SIZES.iter().copied().filter(|size| *size < own && *size >= smallest).collect();
    while sizes.len() > 4 {
        let drop = sizes.iter().rposition(|size| IN_BETWEEN.contains(size)).unwrap_or(sizes.len() - 1);
        sizes.remove(drop);
    }
    sizes
}

/// What Pi keeps free on a model, with its own folder at `home`, and who chose that: nobody, as
/// Pi does not compact by itself (`disabled`); the project's own settings, which Ruddy leaves
/// alone (`project`); the user's entry for the model, which the Context card writes
/// (`settings`); or the user's plain setting or Pi's own (`model-default`).
pub fn pi_reserve_detail(cwd: &str, home: Option<&Path>, model: Option<&str>) -> (Option<u64>, &'static str) {
    let read = |path: PathBuf| std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).map(|settings| settings["compaction"].clone());
    let project = home.filter(|home| pi_trusts(Path::new(cwd), home)).and_then(|_| read(Path::new(cwd).join(".pi").join("settings.json"))).unwrap_or_default();
    let user = home.and_then(|home| read(home.join("settings.json"))).unwrap_or_default();
    let enabled = [&project, &user].iter().find_map(|compaction| compaction["enabled"].as_bool());
    if enabled == Some(false) {
        return (None, "disabled");
    }
    let own = |compaction: &Value| model.and_then(|model| compaction["modelOverrides"][model]["reserveTokens"].as_u64());
    let plain = |compaction: &Value| compaction["reserveTokens"].as_u64();
    // The number is Pi's, as it lays the files over each other (`pi_reserve_in`).
    let reserve = own(&project).or_else(|| own(&user)).or_else(|| plain(&project)).or_else(|| plain(&user)).unwrap_or(PI_RESERVE);
    let source = if own(&project).is_some() || plain(&project).is_some() {
        "project"
    } else if own(&user).is_some() {
        "settings"
    } else {
        "model-default"
    };
    (Some(reserve), source)
}

/// Writes what Pi keeps free on a model into its `settings.json` in `home`
/// (`compaction.modelOverrides[model].reserveTokens`), or takes it out (`None`), leaving the
/// rest of the file as it was. A file Ruddy cannot read as settings is left alone.
pub fn pi_set_model_reserve(home: &Path, model: &str, reserve: Option<u64>) -> Result<(), String> {
    let path = home.join("settings.json");
    let mut settings: Value = match std::fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => serde_json::from_str(&text).map_err(|err| format!("Pi's settings could not be read, so Ruddy left them alone: {err}"))?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(err) => return Err(format!("Pi's settings could not be read: {err}")),
    };
    if !settings.is_object() {
        return Err("Pi's settings are not what Ruddy expects, so Ruddy left them alone.".into());
    }
    match reserve {
        Some(reserve) => {
            let mut at = &mut settings;
            for key in ["compaction", "modelOverrides", model] {
                if !at[key].is_object() {
                    at[key] = json!({});
                }
                at = &mut at[key];
            }
            at["reserveTokens"] = json!(reserve);
        }
        None => {
            let Some(compaction) = settings.get_mut("compaction").and_then(Value::as_object_mut) else { return Ok(()) };
            let Some(overrides) = compaction.get_mut("modelOverrides").and_then(Value::as_object_mut) else { return Ok(()) };
            let Some(entry) = overrides.get_mut(model).and_then(Value::as_object_mut) else { return Ok(()) };
            if entry.remove("reserveTokens").is_none() {
                return Ok(());
            }
            if entry.is_empty() {
                overrides.remove(model);
            }
            if overrides.is_empty() {
                compaction.remove("modelOverrides");
            }
            if compaction.is_empty() {
                settings.as_object_mut().map(|all| all.remove("compaction"));
            }
        }
    }
    std::fs::create_dir_all(home).map_err(|err| format!("Pi's folder could not be made: {err}"))?;
    let text = serde_json::to_string_pretty(&settings).map_err(|err| err.to_string())? + "\n";
    let temporary = home.join(format!(".settings.json.ruddy-{}-{}", std::process::id(), crate::model::new_id()));
    std::fs::write(&temporary, text).map_err(|err| format!("Pi's settings could not be written: {err}"))?;
    std::fs::rename(&temporary, &path).map_err(|err| {
        let _ = std::fs::remove_file(&temporary);
        format!("Pi's settings could not be written: {err}")
    })
}

/// A Codex thread's count with where Codex compacts in it, and who chose that.
pub fn codex_figures(thread: &Thread, saved: &BTreeMap<String, u64>, config_limit: Option<u64>) -> Option<Figures> {
    let count = thread.tokens.as_ref()?;
    let window = count.window.filter(|window| *window > 0)?;
    let (compacts_at, source) = codex_resolve(window, thread.model.as_deref().and_then(|model| saved.get(model)).copied(), config_limit);
    let source = if thread.model.is_none() && source != "env" { "unknown-model" } else { source };
    let sizes = compact_sizes(window, codex_compacts_at(window));
    Some(Figures { compacts_at, source: Some(source.into()), sizes, ..Figures::of(count) })
}

/// A Pi thread's count with where Pi compacts in it, and who chose that, by its settings for
/// the project in `cwd` with its own folder at `home`.
pub fn pi_figures(thread: &Thread, cwd: &str, home: Option<&Path>) -> Option<Figures> {
    let count = thread.tokens.as_ref()?;
    let window = count.window.filter(|window| *window > 0)?;
    let (reserve, source) = pi_reserve_detail(cwd, home, thread.model.as_deref());
    let compacts_at = reserve.and_then(|reserve| pi_compacts_at(window, reserve));
    let source = if thread.model.is_none() { "unknown-model" } else { source };
    let sizes = window.checked_sub(PI_RESERVE).map(|own| compact_sizes(window, own + 1)).unwrap_or_default();
    Some(Figures { compacts_at, source: Some(source.into()), sizes, ..Figures::of(count) })
}

/// The thread's notice after an agent compacted, when it said how full the conversation was before.
pub fn compacted_from(before: Option<u64>) -> String {
    match before.filter(|before| *before > 0) {
        Some(before) => format!("Conversation compacted, down from {} tokens.", runner::tokens(before)),
        None => "Conversation compacted.".to_string(),
    }
}

/// The count in Claude Code's answer to `get_context_usage`: what is in use, the window, and
/// where it compacts by itself (nowhere, when the user turned that off).
pub fn from_claude_report(body: &Value) -> Option<Tokens> {
    let used = body["totalTokens"].as_u64()?;
    let window = body["maxTokens"].as_u64().or(body["rawMaxTokens"].as_u64()).filter(|window| *window > 0)?;
    let compacts_at = if body["isAutoCompactEnabled"] == false {
        None
    } else {
        body["autoCompactThreshold"].as_u64().filter(|at| *at > 0 && *at <= window).or_else(|| claude_compacts_at(window))
    };
    Some(Tokens { context: used, window: Some(window), compacts_at, ..Default::default() })
}

/// Takes a new count for the thread: how full it is, the window and where it compacts. What
/// the thread has read and written over all its turns stays as it was.
pub fn keep(thread: &mut Thread, said: &Tokens) {
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.context = said.context;
    if said.window.is_some() {
        count.window = said.window;
        count.compacts_at = said.compacts_at;
    }
}

/// The model's window and where the agent compacts, now that the run has said which model it
/// is on: a change of model brings its own window.
pub fn window_known(thread: &mut Thread, window: u64, compacts_at: Option<u64>) {
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.window = Some(window);
    count.compacts_at = compacts_at.filter(|at| *at <= window);
}

/// The window a Claude Code run names for its model, at the run's start or in its result.
/// What Claude Code said at the end of a turn may be smaller (`claude_said`): that stands until
/// the model changes, or Claude Code says another.
pub fn claude_window_known(thread: &mut Thread, window: u64, model_changed: bool) {
    let had = thread.tokens.as_ref().and_then(|count| count.window);
    if !model_changed && had.is_some_and(|had| had < window) {
        return;
    }
    let at = thread.tokens.as_ref().and_then(|count| count.compacts_at).filter(|at| *at < window);
    window_known(thread, window, at.or_else(|| claude_compacts_at(window)));
}

/// Who chose Claude Code's window, in its answer to `get_context_usage`: `settings` (the user,
/// with /autocompact), `model-default`, `env`, or Claude Code itself on "auto".
fn picked_by_claude(source: Option<&str>) -> bool {
    !matches!(source, None | Some("settings" | "model-default" | "env" | "unknown-model"))
}

/// Said once in a thread whose window Claude Code made smaller by itself.
const ON_AUTO: &str = "is on auto, which now";

/// Claude Code's own word at the end of a turn on where it compacts: the window it measures
/// against and the point in it. How full the thread is stays as the replies counted it. When
/// Claude Code made the window smaller by itself, the thread says so once, as Claude's app does.
pub fn claude_said(thread: &mut Thread, said: &Tokens, source: Option<&str>) {
    let Some(now) = said.window else { return };
    let was = thread.tokens.as_ref().and_then(|count| count.window);
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.window = Some(now);
    count.compacts_at = said.compacts_at;
    let told = thread.items.iter().any(|item| matches!(item, crate::model::Item::Notice { text, .. } if text.contains(ON_AUTO)));
    if let Some(was) = was.filter(|was| now < *was && picked_by_claude(source) && !told) {
        let (now, was) = (runner::tokens(now), runner::tokens(was));
        thread.notice(format!("This thread {ON_AUTO} compacts near {now} tokens instead of {was}. To opt out, use the Context card or run /autocompact {was}."));
    }
}

/// What Claude Code says in the thread of its own about its window, when it says it: kept once.
pub fn claude_told(thread: &mut Thread, text: &str) {
    if !thread.items.iter().any(|item| matches!(item, crate::model::Item::Notice { text, .. } if text.contains(ON_AUTO))) {
        thread.notice(text.trim());
    }
}

/// The window the agent said for this model on any thread of Ruddy's.
pub fn known_window(threads: &[Thread], agent: &str, model: &str) -> Option<u64> {
    threads
        .iter()
        .filter(|thread| thread.agent == agent && thread.model.as_deref() == Some(model))
        .find_map(|thread| thread.tokens.as_ref().and_then(|count| count.window))
}

/// As `known_window`, from the app's own threads. Holds the store only for the look.
pub fn window_for<R: Runtime>(app: &AppHandle<R>, agent: &str, model: &str) -> Option<u64> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    known_window(&store.data.threads, agent, model)
}

/// The window Claude Code said in a turn's result, for the model the turn ran on. A turn that
/// also used another model for a small job (a title, say) lists both.
pub fn claude_window(result: &Value, model: Option<&str>) -> Option<u64> {
    let models = result["modelUsage"].as_object()?;
    let window_of = |entry: &Value| entry["contextWindow"].as_u64().filter(|window| *window > 0);
    model
        .and_then(|model| models.get(model).and_then(window_of))
        .or_else(|| models.values().filter_map(window_of).max())
}

/// The thread's notice after Claude Code compacted, once it has said how full it is now.
pub fn compacted_note(before: Option<u64>, now: u64) -> String {
    match before {
        Some(before) => format!("Conversation compacted: {} tokens now, down from {}.", runner::tokens(now), runner::tokens(before)),
        None => format!("Conversation compacted: {} tokens now.", runner::tokens(now)),
    }
}

/// One part of what fills the context, for the card that shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub name: String,
    pub tokens: u64,
    /// `used`, or `buffer` for what the agent keeps free to compact in.
    pub kind: String,
}

/// How full a thread's context is, for the card: the count, and what fills it where the agent says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Figures {
    pub used: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compacts_at: Option<u64>,
    pub parts: Vec<Part>,
    /// Who chose the window, where the agent says (Claude Code's `autocompactSource`): the
    /// Context card offers Claude's choice of window by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Where the user may have the agent compact, the largest first, where the card offers
    /// sizes of the model's own (Codex, Grok, Pi): their windows differ from model to model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<u64>,
}

impl Figures {
    pub fn of(count: &Tokens) -> Self {
        Self { used: count.context, window: count.window, compacts_at: count.compacts_at, parts: Vec::new(), source: None, sizes: Vec::new() }
    }
}

/// What fills Claude Code's context, the largest first, from its answer to `get_context_usage`.
/// Tools it has not loaded take no room, and the free space is the card's own to draw.
pub fn claude_parts(body: &Value) -> Vec<Part> {
    let mut used: Vec<Part> = Vec::new();
    let mut buffer: Vec<Part> = Vec::new();
    for part in body["categories"].as_array().into_iter().flatten() {
        let (Some(name), Some(count)) = (part["name"].as_str(), part["tokens"].as_u64().filter(|count| *count > 0)) else {
            continue;
        };
        let deferred = part["isDeferred"] == true || part["kind"] == "deferred";
        match part["kind"].as_str() {
            _ if deferred => {}
            Some("free") => {}
            Some("buffer") => buffer.push(Part { name: name.to_string(), tokens: count, kind: "buffer".into() }),
            // Older answers had no kind: the free space is the one part that is not in use.
            None if name == "Free space" => {}
            _ => used.push(Part { name: name.to_string(), tokens: count, kind: "used".into() }),
        }
    }
    used.sort_by(|a, b| b.tokens.cmp(&a.tokens));
    used.extend(buffer);
    used
}

/// What fills Grok's context, the largest first, from the `context` of `_x.ai/session/info`: the
/// instructions, the tools and the messages in fields of their own, and whatever else it counts
/// (`{"usageCategories": [{"label": "Skills", "tokens": 1120}]}`), which is in none of those.
pub fn grok_parts(context: &Value) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut add = |name: &str, tokens: Option<u64>| {
        // The free space is the card's own to draw.
        let known = name.is_empty() || name.to_lowercase().starts_with("free") || parts.iter().any(|part| part.name.eq_ignore_ascii_case(name));
        if let Some(tokens) = tokens.filter(|tokens| *tokens > 0 && !known) {
            parts.push(Part { name: name.to_string(), tokens, kind: "used".into() });
        }
    };
    for (name, field) in [("System prompt", "systemPromptTokens"), ("Tools", "toolDefinitionsTokens"), ("Messages", "messageTokens")] {
        add(name, context[field].as_u64());
    }
    for other in context["usageCategories"].as_array().into_iter().flatten() {
        add(other["label"].as_str().unwrap_or_default().trim(), other["tokens"].as_u64());
    }
    parts.sort_by(|a, b| b.tokens.cmp(&a.tokens));
    parts
}

/// A Grok thread's count, brought to what the `context` of `_x.ai/session/info` says. None where
/// that has no count: the conversation is empty, or the next turn says how long it is.
pub fn grok_counted(count: Option<Tokens>, context: &Value) -> Option<Tokens> {
    let some = |key: &str| context[key].as_u64().filter(|tokens| *tokens > 0);
    let count = count.unwrap_or_default();
    some("used").map(|used| Tokens { context: used, window: some("total").or(count.window), ..count })
}

/// Calls `each` with the file's lines from the last to the first, until it returns true. A
/// record can run to tens of megabytes, and what is wanted is near its end.
fn lines_back(path: &Path, mut each: impl FnMut(&str) -> bool) -> std::io::Result<()> {
    const STEP: u64 = 1 << 20;
    let mut file = File::open(path)?;
    let mut at = file.metadata()?.len();
    // Bytes from `at` on that have not been handed out: a line cut by the last read, then whole lines.
    let mut held: Vec<u8> = Vec::new();
    loop {
        // Before the first newline is the end of a line that started further back, unless this is the file's start.
        let whole_from = if at == 0 { 0 } else { held.iter().position(|byte| *byte == b'\n').map_or(held.len(), |newline| newline + 1) };
        let mut end = held.len();
        let mut i = end;
        while i > whole_from {
            i -= 1;
            if held[i] == b'\n' {
                if i + 1 < end && each(&String::from_utf8_lossy(&held[i + 1..end])) {
                    return Ok(());
                }
                end = i;
            }
        }
        if end > whole_from && each(&String::from_utf8_lossy(&held[whole_from..end])) {
            return Ok(());
        }
        if at == 0 {
            return Ok(());
        }
        held.truncate(whole_from);
        let take = STEP.min(at);
        at -= take;
        file.seek(SeekFrom::Start(at))?;
        let mut before = vec![0; take as usize];
        file.read_exact(&mut before)?;
        before.extend_from_slice(&held);
        held = before;
    }
}

/// A session id goes into a file name, so it must look like one.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn home() -> Option<PathBuf> {
    crate::sys::home_var().filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// Claude Code's record of a session: `<config>/projects/<folder>/<session>.jsonl`.
pub(crate) fn claude_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".claude")))?;
    let name = format!("{session}.jsonl");
    std::fs::read_dir(config.join("projects")).ok()?.flatten().map(|folder| folder.path().join(&name)).find(|path| path.is_file())
}

/// What Claude Code's record says of the context at its end.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ClaudeEnd {
    /// What the last reply of the main agent read, by Claude Code's measure.
    pub used: Option<u64>,
    /// The model that wrote it.
    pub model: Option<String>,
    /// The conversation was compacted after it, so it no longer says how full it is.
    pub compacted: bool,
}

/// Reads the end of a Claude Code record: its last reply's usage, and whether a compaction came after it.
pub fn claude_end(path: &Path) -> Option<ClaudeEnd> {
    let mut end = ClaudeEnd::default();
    lines_back(path, |line| {
        if line.contains("compact_boundary") {
            if let Ok(entry) = serde_json::from_str::<Value>(line) {
                if entry["subtype"] == "compact_boundary" {
                    end.compacted = true;
                }
            }
            return false;
        }
        if !line.contains("\"assistant\"") {
            return false;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        // Helper agents keep records of their own; an error Claude Code wrote itself read nothing.
        if entry["type"] != "assistant" || entry["isSidechain"] == true || entry["message"]["model"] == "<synthetic>" {
            return false;
        }
        match claude_used(&entry["message"]["usage"]) {
            Some(used) => {
                end.used = Some(used);
                end.model = entry["message"]["model"].as_str().map(str::to_string);
                true
            }
            None => false,
        }
    })
    .ok()?;
    (end.used.is_some() || end.compacted).then_some(end)
}

/// Codex's record of a session: `<home>/sessions/<year>/<month>/<day>/rollout-<when>-<session>.jsonl`,
/// or under `archived_sessions` once archived.
fn codex_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let codex = std::env::var_os("CODEX_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".codex")))?;
    let tail = format!("-{session}.jsonl");
    fn find(folder: &Path, tail: &str, depth: u8) -> Option<PathBuf> {
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth > 0 {
                    if let Some(found) = find(&path, tail, depth - 1) {
                        return Some(found);
                    }
                }
            } else if path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("rollout-") && name.ends_with(tail)) {
                return Some(path);
            }
        }
        None
    }
    find(&codex.join("sessions"), &tail, 3).or_else(|| find(&codex.join("archived_sessions"), &tail, 3))
}

/// The last count in a Codex rollout, as `thread/tokenUsage/updated` would have said it.
pub fn codex_end(path: &Path) -> Option<Tokens> {
    let mut found = None;
    lines_back(path, |line| {
        if !line.contains("token_count") {
            return false;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        let info = &entry["payload"]["info"];
        if entry["payload"]["type"] != "token_count" || info.is_null() {
            return false;
        }
        let (total, last) = (&info["total_token_usage"], &info["last_token_usage"]);
        let window = info["model_context_window"].as_u64().filter(|window| *window > 0);
        found = Some(Tokens {
            input: total["input_tokens"].as_u64().unwrap_or(0),
            cached: total["cached_input_tokens"].as_u64().unwrap_or(0),
            output: total["output_tokens"].as_u64().unwrap_or(0),
            context: last["total_tokens"].as_u64().unwrap_or(0),
            window,
            compacts_at: window.map(codex_compacts_at),
        });
        true
    })
    .ok()?;
    found.filter(|count| count.context > 0)
}

/// Pi's record of a session: `<home>/sessions/<folder>/<when>_<session>.jsonl`.
fn pi_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let tail = format!("_{session}.jsonl");
    let sessions = pi::home()?.join("sessions");
    std::fs::read_dir(sessions).ok()?.flatten().find_map(|folder| {
        std::fs::read_dir(folder.path()).ok()?.flatten().map(|entry| entry.path()).find(|path| {
            path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with(&tail))
        })
    })
}

/// What Pi's record says at its end: the last reply's count and its model (`provider/id`), or
/// that a compaction came after it, so the count is not known until the next reply.
pub fn pi_end(path: &Path) -> Option<(Option<u64>, Option<String>)> {
    let mut found = None;
    lines_back(path, |line| {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        match entry["type"].as_str() {
            Some("compaction") => {
                found = Some((None, None));
                true
            }
            Some("message") => {
                let message = &entry["message"];
                let broken = matches!(message["stopReason"].as_str(), Some("aborted" | "error"));
                if message["role"] != "assistant" || broken {
                    return false;
                }
                let Some(used) = pi_used(&message["usage"]) else { return false };
                let model = match (message["provider"].as_str(), message["model"].as_str()) {
                    (Some(provider), Some(model)) => Some(format!("{provider}/{model}")),
                    _ => None,
                };
                found = Some((Some(used), model));
                true
            }
            _ => false,
        }
    })
    .ok()?;
    found
}

/// The windows of Pi's models, by `provider/id`, as Pi's own list of models has them.
fn pi_windows() -> HashMap<String, u64> {
    let Ok(launch) = pi::Launch::found() else { return HashMap::new() };
    let Ok(listed) = pi::providers::list(&launch) else { return HashMap::new() };
    let mut windows = HashMap::new();
    for provider in listed.providers.as_array().into_iter().flatten() {
        let Some(id) = provider["id"].as_str() else { continue };
        for model in provider["models"].as_array().into_iter().flatten() {
            if let (Some(model), Some(window)) = (model["id"].as_str(), model["context"].as_u64().filter(|window| *window > 0)) {
                windows.insert(format!("{id}/{model}"), window);
            }
        }
    }
    windows
}

/// A thread that has no count yet, and what is needed to find one.
struct Wanting {
    id: String,
    agent: String,
    session: String,
    model: Option<String>,
    cwd: String,
}

/// Gives a count to threads that have none, from the agents' own records of their sessions.
/// An Antigravity thread whose count was kept before Ruddy knew where Antigravity compacts:
/// its window and where it compacts now, by the user's pick for its model, Ruddy's setting or
/// the model's own. `None` where nothing would change, or the model is not one Ruddy knows.
fn agy_placed(thread: &Thread, saved: &BTreeMap<String, u64>, env_override: Option<&str>) -> Option<Tokens> {
    let count = thread.tokens.as_ref().filter(|count| count.compacts_at.is_none())?;
    let (now, _) = agy_figures(thread, saved, env_override)?;
    now.compacts_at?;
    Some(Tokens { context: count.context, window: now.window, compacts_at: now.compacts_at, ..Default::default() })
}

/// Run once, off the main thread, as Ruddy starts. A thread that runs meanwhile counts for itself.
pub fn backfill<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let (wanting, mut windows, placed, codex_saved) = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let data = &store.data;
            // Codex's rollout is its own count, newer than a saved one when a run was cut short: it is always read.
            let wanting: Vec<Wanting> = data
                .threads
                .iter()
                .filter(|thread| thread.agent == "codex" || thread.tokens.as_ref().is_none_or(|count| count.context == 0 && count.window.is_none()))
                .filter_map(|thread| {
                    Some(Wanting {
                        id: thread.id.clone(),
                        agent: thread.agent.clone(),
                        session: thread.session_id.clone()?,
                        model: thread.model.clone(),
                        cwd: data.projects.iter().find(|project| project.id == thread.project_id)?.path.clone(),
                    })
                })
                .collect();
            let codex_saved = data.codex_auto_compact.clone();
            let mut windows: HashMap<(String, String), u64> = HashMap::new();
            for thread in &data.threads {
                if let (Some(model), Some(window)) = (&thread.model, thread.tokens.as_ref().and_then(|count| count.window)) {
                    windows.insert((thread.agent.clone(), model.clone()), window);
                }
            }
            // Counts kept before Ruddy knew where each agent compacts get that too.
            let env_override = agy_env_override();
            let codex_limit_now = codex_config_compact_limit();
            let placed: Vec<(String, Tokens)> = data
                .threads
                .iter()
                .filter_map(|thread| {
                    let count = thread.tokens.as_ref().filter(|count| count.compacts_at.is_none())?;
                    if thread.agent == "agy" {
                        return agy_placed(thread, &data.agy_auto_compact, env_override.as_deref()).map(|count| (thread.id.clone(), count));
                    }
                    let window = count.window?;
                    let at = match thread.agent.as_str() {
                        "claude" => claude_compacts_at(window),
                        "codex" => codex_resolve(window, thread.model.as_ref().and_then(|model| data.codex_auto_compact.get(model)).copied(), codex_limit_now).0,
                        "pi" => pi_compacts_at(window, PI_RESERVE),
                        crate::grok::ID => {
                            let saved = thread.model.as_ref().and_then(|model| data.grok_auto_compact.get(model)).copied();
                            grok_resolve(window, saved, grok_config_percent(thread.model.as_deref())).0
                        }
                        _ => None,
                    }?;
                    Some((thread.id.clone(), Tokens { context: count.context, window: Some(window), compacts_at: Some(at), ..Default::default() }))
                })
                .collect();
            (wanting, windows, placed, codex_saved)
        };
        let mut pi_known: Option<HashMap<String, u64>> = None;
        let codex_limit = codex_config_compact_limit();
        let mut found: Vec<(String, Tokens)> = placed;
        // A compacted Claude Code thread is asked, and the window it says serves the others on its model.
        let mut claude: Vec<(&Wanting, ClaudeEnd)> = wanting
            .iter()
            .filter(|thread| thread.agent == "claude")
            .filter_map(|thread| Some((thread, claude_end(&claude_record(&thread.session)?)?)))
            .collect();
        claude.sort_by_key(|(_, end)| !end.compacted);
        for (thread, end) in claude {
            let model = end.model.clone().or_else(|| thread.model.clone());
            let window = model.as_ref().and_then(|model| windows.get(&("claude".to_string(), model.clone()))).copied();
            let count = match (end.used.filter(|_| !end.compacted), window) {
                (Some(used), Some(window)) => Some(Tokens { context: used, window: Some(window), compacts_at: claude_compacts_at(window), ..Default::default() }),
                // Asking costs nothing: Claude Code reads its record and answers, as it does for Status.
                _ => runner::ask(&app, Some(&thread.id), &thread.cwd, Some(&thread.session), model.as_deref(), &[json!({ "subtype": "get_context_usage" })])
                    .pop()
                    .and_then(Result::ok)
                    .and_then(|said| from_claude_report(&said)),
            };
            if let Some(count) = count {
                if let (Some(model), Some(window)) = (model, count.window) {
                    windows.insert(("claude".to_string(), model), window);
                }
                found.push((thread.id.clone(), count));
            }
        }
        for thread in &wanting {
            match thread.agent.as_str() {
                "codex" => {
                    if let Some(mut count) = codex_record(&thread.session).and_then(|path| codex_end(&path)) {
                        // A point the user picked, or Codex's settings, stand over Codex's own 90%.
                        if let Some(window) = count.window {
                            let saved = thread.model.as_ref().and_then(|model| codex_saved.get(model)).copied();
                            count.compacts_at = codex_resolve(window, saved, codex_limit).0;
                        }
                        found.push((thread.id.clone(), count));
                    }
                }
                "pi" => {
                    let Some((used, model)) = pi_record(&thread.session).and_then(|path| pi_end(&path)) else { continue };
                    let Some(model) = model.or_else(|| thread.model.clone()) else { continue };
                    let window = windows.get(&("pi".to_string(), model.clone())).copied().or_else(|| pi_known.get_or_insert_with(pi_windows).get(&model).copied());
                    if let Some(window) = window {
                        let compacts_at = pi_compacts_at(window, pi_reserve(&thread.cwd, pi::home().as_deref(), Some(&model)));
                        found.push((thread.id.clone(), Tokens { context: used.unwrap_or(0), window: Some(window), compacts_at, ..Default::default() }));
                    }
                }
                _ => {}
            }
        }
        if found.is_empty() {
            return;
        }
        for (id, count) in &found {
            update_thread(&app, id, false, |thread| {
                // A run since Ruddy started counts for itself.
                if thread.status != crate::model::Status::Working && thread.status != crate::model::Status::Waiting {
                    if count.input > 0 || count.output > 0 {
                        thread.tokens = Some(count.clone());
                    } else {
                        keep(thread, count);
                    }
                }
            });
        }
        app.state::<AppState>().store.lock().unwrap().save();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn each_agent_is_measured_its_own_way() {
        // Claude Code counts what the request read, the cache included, and not what it wrote.
        let usage = json!({ "input_tokens": 2, "cache_creation_input_tokens": 1472, "cache_read_input_tokens": 847_838, "output_tokens": 1567 });
        assert_eq!(claude_used(&usage), Some(849_312));
        assert_eq!(claude_used(&json!({ "input_tokens": 0, "output_tokens": 4 })), None);
        assert_eq!(claude_compacts_at(1_000_000), Some(967_000));
        // Codex's window is 95% of the model's, and it compacts at 90% of the model's.
        assert_eq!(codex_compacts_at(258_400), 244_800);
        // Pi counts all of the last reply, or its parts when there is no total.
        assert_eq!(pi_used(&json!({ "input": 257, "output": 297, "cacheRead": 36_096, "cacheWrite": 0, "totalTokens": 36_650 })), Some(36_650));
        assert_eq!(pi_used(&json!({ "input": 10, "output": 5, "cacheRead": 0, "cacheWrite": 1 })), Some(16));
        assert_eq!(pi_compacts_at(272_000, PI_RESERVE), Some(255_616));
        // The harness fills 80% of its window, less when what a reply may write would not fit.
        assert_eq!(dsh_compacts_at(1_048_576, 256_000), Some(727_040));
        assert_eq!(dsh_compacts_at(2_000_000, 100_000), Some(1_600_000));
        assert_eq!(dsh_compacts_at(100_000, 1_000), Some(33_464));
        assert_eq!(dsh_compacts_at(20_000, 1_000), None);
        assert_eq!(compacted_from(Some(245_013)), "Conversation compacted, down from 245k tokens.");
        assert_eq!(compacted_from(Some(0)), "Conversation compacted.");
        assert_eq!(compacted_from(None), "Conversation compacted.");
    }

    fn a_claude_thread(window: u64, compacts_at: u64) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "claude", "sessionId": "s", "model": "claude-opus-5-5", "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap();
        thread.tokens = Some(Tokens { context: 120_000, window: Some(window), compacts_at: Some(compacts_at), ..Default::default() });
        thread
    }

    fn an_agy_thread(model: Option<&str>, tokens: Option<Tokens>) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "a", "projectId": "p", "title": "t", "agent": "agy", "sessionId": "s", "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap();
        thread.model = model.map(str::to_string);
        thread.tokens = tokens;
        thread
    }

    #[test]
    fn antigravity_compacts_where_its_own_context_command_says() {
        for model in ["gemini-4-neon", "gemini-4-carbon", "gemini-helium", "gemini-4-hydrogen", "gemini-pro-orchestrator-neon", "gemini-pro-orchestrator"] {
            assert_eq!(agy_default_compacts_at(Some(model), 1_048_576), Some(512_000), "{model}");
        }
        for model in ["claude-opus-5-5", "claude-sonnet-5-5"] {
            // Claude Code's auto for 1M models, not the 840k Antigravity would pick by itself.
            assert_eq!(agy_default_compacts_at(Some(model), 1_000_000), Some(400_000), "{model}");
        }
        // Never past the window, nothing for a model Ruddy does not know or a window of nothing.
        assert_eq!(agy_default_compacts_at(Some("gemini-4-neon"), 300_000), Some(300_000));
        assert_eq!(agy_default_compacts_at(Some("claude-opus-5-5"), 300_000), Some(300_000));
        assert_eq!(agy_default_compacts_at(Some("claude-opus-5-5"), 500_000), Some(400_000));
        assert_eq!(agy_default_compacts_at(Some("gpt-oss-120b"), 1_000_000), None);
        assert_eq!(agy_default_compacts_at(None, 1_000_000), None);
        assert_eq!(agy_default_compacts_at(Some("gemini-4-neon"), 0), None);
    }

    #[test]
    fn antigravity_s_whole_window_is_what_it_said_or_the_model_s_own() {
        assert_eq!(agy_raw_window(Some("gemini-4-neon"), Some(1_048_576)), Some(1_048_576));
        assert_eq!(agy_raw_window(Some("claude-opus-5-5"), Some(1_000_000)), Some(1_000_000));
        // A thread keeps the smaller ceiling: the model's own whole window stands in.
        assert_eq!(agy_raw_window(Some("gemini-4-neon"), Some(512_000)), Some(1_048_576));
        assert_eq!(agy_raw_window(Some("gemini-4-neon"), Some(400_000)), Some(1_048_576));
        assert_eq!(agy_raw_window(Some("claude-sonnet-5-5"), Some(400_000)), Some(1_000_000));
        assert_eq!(agy_raw_window(Some("gemini-4-neon"), None), Some(1_048_576));
        assert_eq!(agy_raw_window(Some("claude-opus-5-5"), None), Some(1_000_000));
        // A model Ruddy does not know: what it said, if anything.
        assert_eq!(agy_raw_window(Some("gpt-oss-120b"), Some(131_072)), Some(131_072));
        assert_eq!(agy_raw_window(Some("gpt-oss-120b"), Some(2_000_000)), Some(2_000_000));
        assert_eq!(agy_raw_window(None, None), None);
        assert_eq!(agy_raw_window(None, Some(0)), None);
    }

    #[test]
    fn antigravity_s_override_is_read_as_antigravity_reads_it() {
        let raw = 1_048_576;
        assert_eq!(parse_agy_override("400000", raw), Some(400_000));
        assert_eq!(parse_agy_override(" 400000 ", raw), Some(400_000));
        assert_eq!(parse_agy_override("400K", raw), Some(400_000));
        assert_eq!(parse_agy_override("400k", raw), Some(400_000));
        assert_eq!(parse_agy_override("0.5M", raw), Some(500_000));
        assert_eq!(parse_agy_override("1m", raw), Some(1_000_000));
        assert_eq!(parse_agy_override("12.5k", raw), Some(12_500));
        assert_eq!(parse_agy_override("80%", raw), Some(838_861));
        assert_eq!(parse_agy_override("50%", 1_000_000), Some(500_000));
        assert_eq!(parse_agy_override("100%", raw), Some(raw));
        // Never past the window.
        assert_eq!(parse_agy_override("2000000", raw), Some(raw));
        assert_eq!(parse_agy_override("5M", 1_000_000), Some(1_000_000));
        // Nothing else.
        for bad in ["", "  ", "0", "0k", "0%", "150%", "-5", "-5k", "abc", "4 00k", "1.2.3k", ".k", "k", "%", "40e3", "1g"] {
            assert_eq!(parse_agy_override(bad, raw), None, "{bad:?}");
        }
        assert_eq!(parse_agy_override("400000", 0), None);
    }

    #[test]
    fn antigravity_s_window_is_the_user_s_then_ruddy_s_setting_then_the_model_s() {
        let gemini = Some("gemini-4-neon");
        assert_eq!(agy_resolve(gemini, 1_048_576, Some(400_000), Some("600k")), (400_000, Some(400_000), "settings"));
        assert_eq!(agy_resolve(gemini, 1_048_576, Some(2_000_000), None), (1_048_576, Some(1_048_576), "settings"));
        assert_eq!(agy_resolve(gemini, 1_048_576, None, Some("600k")), (600_000, Some(600_000), "env"));
        // A setting Antigravity would not read is passed over.
        assert_eq!(agy_resolve(gemini, 1_048_576, None, Some("lots")), (512_000, Some(512_000), "model-default"));
        assert_eq!(agy_resolve(gemini, 1_048_576, None, None), (512_000, Some(512_000), "model-default"));
        assert_eq!(agy_resolve(Some("claude-opus-5-5"), 1_000_000, None, None), (400_000, Some(400_000), "model-default"));
        assert_eq!(agy_resolve(Some("gpt-oss-120b"), 131_072, None, None), (131_072, None, "unknown-model"));
        assert_eq!(agy_resolve(None, 1_000_000, None, Some("80%")), (800_000, Some(800_000), "env"));
    }

    #[test]
    fn an_antigravity_thread_is_measured_against_where_it_compacts() {
        let mut saved = BTreeMap::new();
        let count = |context, window| Some(Tokens { input: 9, context, window: Some(window), ..Default::default() });
        let thread = an_agy_thread(Some("gemini-4-neon"), count(12_000, 1_048_576));
        let (now, source) = agy_figures(&thread, &saved, None).unwrap();
        assert_eq!((now.context, now.window, now.compacts_at, now.input, source), (12_000, Some(512_000), Some(512_000), 9, "model-default"));
        saved.insert("gemini-4-neon".to_string(), 400_000);
        let (now, source) = agy_figures(&thread, &saved, Some("600k")).unwrap();
        assert_eq!((now.window, now.compacts_at, source), (Some(400_000), Some(400_000), "settings"));
        // Picked 400k, then back to auto: the model's whole window is known still.
        let narrowed = an_agy_thread(Some("gemini-4-neon"), count(12_000, 400_000));
        let (now, _) = agy_figures(&narrowed, &BTreeMap::new(), None).unwrap();
        assert_eq!(now.window, Some(512_000));
        assert!(agy_figures(&an_agy_thread(Some("gemini-4-neon"), None), &saved, None).is_none());
        let unknown = an_agy_thread(Some("gpt-oss-120b"), count(1_000, 131_072));
        assert_eq!(agy_figures(&unknown, &saved, None).map(|(now, source)| (now.window, now.compacts_at, source)), Some((Some(131_072), None, "unknown-model")));
    }

    #[test]
    fn antigravity_is_started_on_claude_s_auto_and_never_over_the_user_s_setting() {
        // On auto: Claude models get 400k, as Claude Code's auto; the others compact at 512k by themselves.
        assert_eq!(agy_spawn_override(Some("claude-opus-5-5"), None, None), Some(400_000));
        assert_eq!(agy_spawn_override(Some("claude-sonnet-5-5"), None, None), Some(400_000));
        assert_eq!(agy_spawn_override(Some("gemini-4-neon"), None, None), None);
        assert_eq!(agy_spawn_override(Some("gemini-pro-orchestrator"), None, None), None);
        assert_eq!(agy_spawn_override(Some("gpt-oss-120b"), None, None), None);
        assert_eq!(agy_spawn_override(None, None, None), None);
        // The user's own setting outside Ruddy is left as it is.
        assert_eq!(agy_spawn_override(Some("claude-opus-5-5"), None, Some("700k")), None);
        assert_eq!(agy_spawn_override(Some("gemini-4-neon"), None, Some("700k")), None);
        // A pick on the Context card comes first, on any model.
        assert_eq!(agy_spawn_override(Some("claude-opus-5-5"), Some(800_000), Some("700k")), Some(800_000));
        assert_eq!(agy_spawn_override(Some("gemini-4-neon"), Some(300_000), None), Some(300_000));
        // What it is started with is where the card says it compacts.
        for model in ["claude-opus-5-5", "gemini-4-neon"] {
            let raw = agy_raw_window(Some(model), None).unwrap();
            let (_, at, _) = agy_resolve(Some(model), raw, None, None);
            assert_eq!(agy_spawn_override(Some(model), None, None).or(agy_default_compacts_at(Some(model), raw)), at, "{model}");
        }
    }

    #[test]
    fn a_window_picked_for_antigravity_leaves_room() {
        assert_eq!(agy_pick_ok(400_000, 1_048_576, 0), Ok(()));
        assert_eq!(agy_pick_ok(100_000, 1_048_576, 0), Ok(()));
        assert_eq!(agy_pick_ok(1_048_576, 1_048_576, 0), Ok(()));
        assert!(agy_pick_ok(99_999, 1_048_576, 0).is_err());
        assert!(agy_pick_ok(1_048_577, 1_048_576, 0).is_err());
        assert!(agy_pick_ok(1_000_000, 840_000, 0).is_err());
        assert_eq!(agy_pick_ok(400_000, 1_048_576, 349_999), Ok(()));
        assert!(agy_pick_ok(400_000, 1_048_576, 350_000).is_err());
        assert!(agy_pick_ok(200_000, 1_048_576, 300_000).is_err());
    }

    #[test]
    fn old_antigravity_counts_get_where_it_compacts() {
        let mut saved = BTreeMap::new();
        let raw = Some(Tokens { context: 30_000, window: Some(1_048_576), ..Default::default() });
        let gemini = an_agy_thread(Some("gemini-4-carbon"), raw.clone());
        assert_eq!(agy_placed(&gemini, &saved, None), Some(Tokens { context: 30_000, window: Some(512_000), compacts_at: Some(512_000), ..Default::default() }));
        let claude = an_agy_thread(Some("claude-sonnet-5-5"), Some(Tokens { context: 5, window: Some(1_000_000), ..Default::default() }));
        assert_eq!(agy_placed(&claude, &saved, None).and_then(|count| count.compacts_at), Some(400_000));
        assert_eq!(agy_placed(&gemini, &saved, Some("700k")).and_then(|count| count.compacts_at), Some(700_000));
        saved.insert("gemini-4-carbon".to_string(), 300_000);
        assert_eq!(agy_placed(&gemini, &saved, Some("700k")).map(|count| (count.window, count.compacts_at)), Some((Some(300_000), Some(300_000))));
        // Nothing for a count that knows already, a model Ruddy does not know, or no count.
        let placed = an_agy_thread(Some("gemini-4-carbon"), Some(Tokens { context: 1, window: Some(512_000), compacts_at: Some(512_000), ..Default::default() }));
        assert_eq!(agy_placed(&placed, &saved, None), None);
        assert_eq!(agy_placed(&an_agy_thread(Some("gpt-oss-120b"), raw.clone()), &saved, None), None);
        assert_eq!(agy_placed(&an_agy_thread(Some("gemini-4-carbon"), None), &saved, None), None);
    }

    fn a_place() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-context-{}-{}", std::process::id(), crate::model::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn codex_s_own_limit_is_read_from_the_top_of_its_config() {
        let dir = a_place();
        let file = dir.join("config.toml");
        let read = |text: &str| {
            std::fs::write(&file, text).unwrap();
            codex_config_compact_limit_in(&file)
        };
        assert_eq!(read("model = \"gpt-6.3-astra\"\nmodel_auto_compact_token_limit = 200000\n"), Some(200_000));
        assert_eq!(read("  model_auto_compact_token_limit=180_000   # smaller\n"), Some(180_000));
        assert_eq!(read("# model_auto_compact_token_limit = 1\nmodel_auto_compact_token_limit = 150000"), Some(150_000));
        // Under a section it is that section's, not Codex's own.
        assert_eq!(read("model = \"x\"\n[profiles.fast]\nmodel_auto_compact_token_limit = 100000\n"), None);
        assert_eq!(read("[mcp_servers.x]\ncommand = \"y\"\n"), None);
        for bad in ["model_auto_compact_token_limit = 0", "model_auto_compact_token_limit = \"200000\"", "model_auto_compact_token_limit = -5", "model_auto_compact_token_limit = 2e5", "model_auto_compact_token_limit =", ""] {
            assert_eq!(read(bad), None, "{bad:?}");
        }
        assert_eq!(codex_config_compact_limit_in(&dir.join("missing.toml")), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn codex_compacts_where_the_user_picked_its_config_says_or_at_its_own_90_percent() {
        assert_eq!(codex_resolve(258_400, None, None), (Some(244_800), "model-default"));
        assert_eq!(codex_resolve(475_000, None, None), (Some(450_000), "model-default"));
        assert_eq!(codex_resolve(950_000, None, None), (Some(900_000), "model-default"));
        assert_eq!(codex_resolve(258_400, Some(200_000), Some(150_000)), (Some(200_000), "settings"));
        assert_eq!(codex_resolve(258_400, Some(400_000), None), (Some(244_800), "settings"), "never past its own");
        assert_eq!(codex_resolve(258_400, None, Some(150_000)), (Some(150_000), "env"));
        assert_eq!(codex_resolve(258_400, None, Some(900_000)), (Some(258_400), "env"));
        assert_eq!(codex_resolve(258_400, Some(0), Some(0)), (Some(244_800), "model-default"));
        assert_eq!(codex_resolve(0, Some(200_000), None), (None, "unknown-model"));
    }

    #[test]
    fn a_point_picked_for_codex_or_pi_fits_the_model_s_window() {
        assert_eq!(codex_pick_ok(200_000, 258_400, 30_000), Ok(()));
        assert_eq!(codex_pick_ok(244_800, 258_400, 0), Ok(()));
        assert!(codex_pick_ok(244_801, 258_400, 0).is_err());
        assert!(codex_pick_ok(99_999, 258_400, 0).is_err());
        assert_eq!(codex_pick_ok(100_000, 258_400, 49_999), Ok(()));
        assert!(codex_pick_ok(100_000, 258_400, 50_000).is_err());
        // A small window: 64k at the least, 32k of room.
        assert_eq!(codex_pick_ok(64_000, 128_000, 31_999), Ok(()));
        assert!(codex_pick_ok(64_000, 128_000, 32_000).is_err());
        assert!(codex_pick_ok(100_000, 50_000, 0).is_err());

        assert_eq!(pi_pick_ok(255_616, 272_000, 0), Ok(()));
        assert!(pi_pick_ok(255_617, 272_000, 0).is_err(), "Pi keeps its 16,384");
        assert_eq!(pi_pick_ok(100_000, 272_000, 0), Ok(()));
        assert!(pi_pick_ok(64_000, 272_000, 0).is_err());
        assert_eq!(pi_pick_ok(64_000, 128_000, 0), Ok(()));
        assert_eq!(pi_pick_ok(100_000, 128_000, 67_999), Ok(()));
        assert!(pi_pick_ok(100_000, 128_000, 68_000).is_err());
        assert!(pi_pick_ok(200_000, 272_000, 150_000).is_err());
        assert!(pi_pick_ok(64_000, 10_000, 0).is_err());
        assert!(pi_pick_ok(64_000, 70_000, 0).is_err(), "too small to offer anything");
    }

    #[test]
    fn grok_s_own_share_is_read_from_its_settings_for_the_model_or_for_all() {
        let dir = a_place();
        let file = dir.join("config.toml");
        let read = |text: &str, model: Option<&str>| {
            std::fs::write(&file, text).unwrap();
            grok_config_percent_in(&file, model)
        };
        let both = "[cli]\nauto_compact_threshold_percent = 1\n\n[session]\nauto_compact_threshold_percent = 70 # sooner\n\n[model.\"grok-4.7\"]\nname = \"x\"\nauto_compact_threshold_percent = 60\n";
        assert_eq!(read(both, Some("grok-4.7")), Some(60), "the model's own goes first, dots and all");
        assert_eq!((read(both, Some("grok-4.6")), read(both, None)), (Some(70), Some(70)));
        assert_eq!(read("[model.grok-build]\nauto_compact_threshold_percent=55\n", Some("grok-build")), Some(55));
        for bad in ["", "auto_compact_threshold_percent = 70", "[session]\nauto_compact_threshold_percent = 0", "[session]\nauto_compact_threshold_percent = 101", "[session]\n# auto_compact_threshold_percent = 70", "[session]\nauto_compact_threshold_percent = \"70\""] {
            assert_eq!(read(bad, Some("grok-4.7")), None, "{bad:?}");
        }
        assert_eq!(grok_config_percent_in(&dir.join("missing.toml"), None), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn grok_compacts_where_the_user_picked_its_settings_say_or_at_its_own_85_percent() {
        assert_eq!(grok_resolve(256_000, None, None), (Some(217_600), "model-default"));
        assert_eq!(grok_resolve(256_000, Some(200_000), Some(50)), (Some(200_000), "settings"));
        assert_eq!(grok_resolve(256_000, Some(250_000), None), (Some(217_600), "settings"), "never past its own");
        assert_eq!(grok_resolve(256_000, None, Some(50)), (Some(128_000), "env"));
        assert_eq!(grok_resolve(256_000, None, Some(95)), (Some(243_200), "env"));
        assert_eq!(grok_resolve(256_000, Some(0), None), (Some(217_600), "model-default"));
        assert_eq!(grok_resolve(0, Some(200_000), Some(50)), (None, "unknown-model"));
        // It takes only a share: one that never goes past the point.
        assert_eq!((grok_percent(200_000, 256_000), grok_percent(100_000, 256_000), grok_percent(217_600, 256_000)), (Some(78), Some(39), Some(85)));
        assert_eq!((grok_percent(1, 256_000), grok_percent(900_000, 256_000), grok_percent(1, 0), grok_percent(0, 1)), (Some(1), Some(100), None, None));

        assert_eq!(grok_pick_ok(200_000, 256_000, 30_000), Ok(()));
        assert_eq!(grok_pick_ok(217_600, 256_000, 0), Ok(()));
        assert!(grok_pick_ok(217_601, 256_000, 0).is_err(), "later than it does by itself");
        assert!(grok_pick_ok(99_999, 256_000, 0).is_err());
        assert!(grok_pick_ok(100_000, 256_000, 50_000).is_err(), "no room");
        assert_eq!(grok_pick_ok(64_000, 128_000, 31_999), Ok(()));
    }

    /// As `_x.ai/session/info` has it in Grok 2.0.31.
    #[test]
    fn what_fills_a_grok_session_is_in_parts() {
        let part = |name: &str, tokens: u64| Part { name: name.into(), tokens, kind: "used".into() };
        let context = json!({
            "used": 5_193, "total": 256_000, "systemPromptTokens": 378, "toolDefinitionsTokens": 3_327, "messageTokens": 200,
            "usageCategories": [{ "label": "Skills", "tokens": 1_120 }, { "label": "MCP tools", "tokens": 0 }, { "label": "Messages", "tokens": 200 }, { "label": "Free space", "tokens": 250_807 }, { "label": " ", "tokens": 4 }, { "tokens": 5 }, { "label": "Memory" }],
        });
        assert_eq!(grok_parts(&context), [part("Tools", 3_327), part("Skills", 1_120), part("System prompt", 378), part("Messages", 200)]);
        for none in [Value::Null, json!({}), json!({ "used": 5, "usageCategories": "many", "messageTokens": "two" })] {
            assert!(grok_parts(&none).is_empty(), "{none}");
        }
    }

    #[test]
    fn a_grok_thread_s_count_is_what_the_session_says_now() {
        let count = Tokens { context: 10, window: Some(200_000), compacts_at: Some(150_000), ..Default::default() };
        let now = grok_counted(Some(count.clone()), &json!({ "used": 5_193, "total": 256_000 })).unwrap();
        assert_eq!((now.context, now.window, now.compacts_at), (5_193, Some(256_000), Some(150_000)));
        assert_eq!(grok_counted(Some(count.clone()), &json!({ "used": 7 })).unwrap().window, Some(200_000));
        assert_eq!(grok_counted(None, &json!({ "used": 7 })).map(|now| (now.context, now.window)), Some((7, None)));
        for none in [json!({ "used": 0, "total": 256_000 }), json!({}), Value::Null] {
            assert_eq!(grok_counted(Some(count.clone()), &none), None, "{none}");
        }
    }

    #[test]
    fn a_grok_thread_shows_where_it_compacts() {
        let mut grok = an_agy_thread(Some("grok-4.7"), Some(Tokens { context: 10, window: Some(256_000), ..Default::default() }));
        grok.agent = crate::grok::ID.into();
        let shown = |thread: &Thread, saved: &BTreeMap<String, u64>, percent| grok_figures(thread, saved, percent).map(|f| (f.window, f.compacts_at, f.source, f.sizes));
        let none = BTreeMap::new();
        let sizes = vec![200_000, 150_000, 100_000];
        assert_eq!(shown(&grok, &none, None), Some((Some(256_000), Some(217_600), Some("model-default".into()), sizes.clone())));
        assert_eq!(shown(&grok, &none, Some(50)), Some((Some(256_000), Some(128_000), Some("env".into()), sizes.clone())));
        let saved = BTreeMap::from([("grok-4.7".to_string(), 150_000)]);
        assert_eq!(shown(&grok, &saved, Some(50)), Some((Some(256_000), Some(150_000), Some("settings".into()), sizes)));
        grok.model = None;
        assert_eq!(shown(&grok, &saved, None).and_then(|f| f.2), Some("unknown-model".into()));
        grok.tokens = None;
        assert_eq!(shown(&grok, &saved, None), None);
    }

    #[test]
    fn the_points_offered_fit_each_model_s_window() {
        // Codex: below its own 90%.
        assert_eq!(compact_sizes(258_400, codex_compacts_at(258_400)), [200_000, 150_000, 100_000]);
        assert_eq!(compact_sizes(475_000, codex_compacts_at(475_000)), [400_000, 300_000, 200_000, 100_000]);
        assert_eq!(compact_sizes(950_000, codex_compacts_at(950_000)), [800_000, 600_000, 400_000, 200_000]);
        // Pi: no later than its own 16,384 below the window.
        let pi = |window: u64| compact_sizes(window, window - PI_RESERVE + 1);
        assert_eq!(pi(272_000), [200_000, 150_000, 100_000]);
        assert_eq!(pi(200_000), [150_000, 100_000]);
        assert_eq!(pi(128_000), [100_000, 64_000]);
        assert_eq!(pi(1_000_000), [800_000, 600_000, 400_000, 200_000]);
        assert_eq!(pi(400_000), [300_000, 200_000, 150_000, 100_000]);
        assert!(compact_sizes(80_000, 63_616).is_empty());
    }

    /// A project Pi trusts and its own folder, for Pi's settings.
    fn pi_places() -> (PathBuf, PathBuf, PathBuf, String) {
        let root = a_place();
        let (home, project) = (root.join("agent"), root.join("project"));
        std::fs::create_dir_all(project.join(".pi")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let cwd = project.to_string_lossy().to_string();
        (root, home, project, cwd)
    }

    #[test]
    fn what_pi_keeps_free_says_who_chose_it() {
        let (root, home, project, cwd) = pi_places();
        let model = Some("openai/gpt-6.3");
        let user = |text: &str| std::fs::write(home.join("settings.json"), text).unwrap();
        let theirs = |text: &str| std::fs::write(project.join(".pi/settings.json"), text).unwrap();
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(PI_RESERVE), "model-default"));
        assert_eq!(pi_reserve_detail(&cwd, None, model), (Some(PI_RESERVE), "model-default"));
        user(r#"{ "compaction": { "reserveTokens": 30000 } }"#);
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(30_000), "model-default"));
        user(r#"{ "compaction": { "reserveTokens": 30000, "modelOverrides": { "openai/gpt-6.3": { "reserveTokens": 72000 } } } }"#);
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(72_000), "settings"));
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), Some("anthropic/claude-opus-5-5")), (Some(30_000), "model-default"));
        // A project's settings count only where Pi trusts it.
        theirs(r#"{ "compaction": { "modelOverrides": { "openai/gpt-6.3": { "reserveTokens": 50000 } } } }"#);
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(72_000), "settings"));
        std::fs::write(home.join("trust.json"), serde_json::to_string(&json!({ project.canonicalize().unwrap().to_string_lossy(): true })).unwrap()).unwrap();
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(50_000), "project"));
        assert_eq!(pi_reserve(&cwd, Some(&home), model), 50_000, "the same number Pi's count uses");
        theirs(r#"{ "compaction": { "enabled": false } }"#);
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (None, "disabled"));
        // The nearest file that says decides: the project's turns it back on.
        theirs(r#"{ "compaction": { "enabled": true } }"#);
        user(r#"{ "compaction": { "enabled": false } }"#);
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (Some(PI_RESERVE), "model-default"));
        theirs("{}");
        assert_eq!(pi_reserve_detail(&cwd, Some(&home), model), (None, "disabled"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ruddy_writes_pi_s_settings_for_one_model_and_leaves_the_rest() {
        let (root, home, _, _) = pi_places();
        let file = home.join("settings.json");
        let read = || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap();
        // No file yet, nor folder: both are made.
        let fresh = root.join("new-agent");
        pi_set_model_reserve(&fresh, "openai/gpt-6.3", Some(72_000)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(fresh.join("settings.json")).unwrap()).unwrap(), json!({ "compaction": { "modelOverrides": { "openai/gpt-6.3": { "reserveTokens": 72_000 } } } }));
        pi_set_model_reserve(&fresh, "openai/gpt-6.3", None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(fresh.join("settings.json")).unwrap()).unwrap(), json!({}), "emptied, and tidied");

        let theirs = json!({
            "defaultProvider": "openai", "theme": "dark", "packages": ["a", "b"],
            "compaction": { "reserveTokens": 20_000, "keepRecentTokens": 9_000, "modelOverrides": { "anthropic/claude-opus-5-5": { "reserveTokens": 40_000, "keepRecentTokens": 1 } } },
        });
        std::fs::write(&file, serde_json::to_string_pretty(&theirs).unwrap()).unwrap();
        pi_set_model_reserve(&home, "openai/gpt-6.3", Some(72_000)).unwrap();
        let mut want = theirs.clone();
        want["compaction"]["modelOverrides"]["openai/gpt-6.3"] = json!({ "reserveTokens": 72_000 });
        assert_eq!(read(), want);
        pi_set_model_reserve(&home, "openai/gpt-6.3", Some(100_000)).unwrap();
        assert_eq!(read()["compaction"]["modelOverrides"]["openai/gpt-6.3"]["reserveTokens"], 100_000);
        pi_set_model_reserve(&home, "openai/gpt-6.3", None).unwrap();
        assert_eq!(read(), theirs, "back as it was");
        // Taking out a model's entry keeps what else it says.
        pi_set_model_reserve(&home, "anthropic/claude-opus-5-5", None).unwrap();
        assert_eq!(read()["compaction"]["modelOverrides"]["anthropic/claude-opus-5-5"], json!({ "keepRecentTokens": 1 }));
        assert_eq!(read()["compaction"]["reserveTokens"], 20_000);
        // Nothing to take out: the file stays as it is.
        let before = std::fs::read_to_string(&file).unwrap();
        pi_set_model_reserve(&home, "openai/nothing", None).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        // A file that is not settings is never written over.
        std::fs::write(&file, "{ not json").unwrap();
        assert!(pi_set_model_reserve(&home, "openai/gpt-6.3", Some(72_000)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
        std::fs::write(&file, "[1, 2]").unwrap();
        assert!(pi_set_model_reserve(&home, "openai/gpt-6.3", Some(72_000)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[1, 2]");
        // No temporary file is left behind.
        let left: Vec<String> = std::fs::read_dir(&home).unwrap().filter_map(|entry| entry.ok()).map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.contains("ruddy")).collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn codex_and_pi_threads_show_where_they_compact() {
        let (root, home, _, cwd) = pi_places();
        let mut pi = an_agy_thread(Some("openai/gpt-6.3"), Some(Tokens { context: 10, window: Some(272_000), ..Default::default() }));
        pi.agent = "pi".into();
        let shown = pi_figures(&pi, &cwd, Some(&home)).unwrap();
        assert_eq!((shown.window, shown.compacts_at, shown.source.as_deref()), (Some(272_000), Some(255_616), Some("model-default")));
        pi.model = None;
        assert_eq!(pi_figures(&pi, &cwd, Some(&home)).and_then(|f| f.source), Some("unknown-model".into()));
        let mut codex = an_agy_thread(Some("gpt-6.3-astra"), Some(Tokens { context: 10, window: Some(475_000), ..Default::default() }));
        codex.agent = "codex".into();
        let saved = BTreeMap::from([("gpt-6.3-astra".to_string(), 300_000)]);
        let shown = codex_figures(&codex, &saved, None).unwrap();
        assert_eq!((shown.window, shown.compacts_at, shown.source.as_deref(), shown.sizes), (Some(475_000), Some(300_000), Some("settings"), vec![400_000, 300_000, 200_000, 100_000]));
        codex.model = None;
        assert_eq!(codex_figures(&codex, &saved, None).and_then(|f| f.source), Some("unknown-model".into()));
        assert_eq!(codex_figures(&codex, &saved, Some(200_000)).and_then(|f| f.source), Some("env".into()));
        let _ = std::fs::remove_dir_all(root);
    }

    fn notices(thread: &Thread) -> Vec<&str> {
        thread.items.iter().filter_map(|item| match item { crate::model::Item::Notice { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    #[test]
    fn claude_codes_own_window_is_the_one_measured_and_a_lower_one_on_auto_is_said_once() {
        // Set with /autocompact: measured against, not said (the user set it, and Claude Code replied).
        let mut thread = a_claude_thread(1_000_000, 967_000);
        let said = Tokens { context: 13_342, window: Some(400_000), compacts_at: Some(367_000), ..Default::default() };
        claude_said(&mut thread, &said, Some("settings"));
        let count = thread.tokens.clone().unwrap();
        assert_eq!((count.context, count.window, count.compacts_at), (120_000, Some(400_000), Some(367_000)), "the replies' count stays");
        assert!(notices(&thread).is_empty());
        // The model's window from the next run does not widen it; another model's does.
        claude_window_known(&mut thread, 1_000_000, false);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(400_000), Some(367_000))));
        claude_window_known(&mut thread, 200_000, false);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(200_000), Some(167_000))), "a smaller window narrows it");
        claude_window_known(&mut thread, 1_000_000, true);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(1_000_000), Some(167_000))));
        // Back on auto: Claude Code's own word widens it again.
        claude_said(&mut thread, &Tokens { window: Some(1_000_000), compacts_at: Some(967_000), ..Default::default() }, Some("model-default"));
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(1_000_000), Some(967_000))));
        assert!(notices(&thread).is_empty());

        // Made smaller by Claude Code itself on auto: said once, in the words of Claude's app.
        let mut thread = a_claude_thread(1_000_000, 967_000);
        claude_said(&mut thread, &said, Some("experiment"));
        claude_said(&mut thread, &said, Some("experiment"));
        assert_eq!(
            notices(&thread),
            ["This thread is on auto, which now compacts near 400k tokens instead of 1m. To opt out, use the Context card or run /autocompact 1m."]
        );
        // What Claude Code says of it itself is not said a second time.
        claude_told(&mut thread, "This session is on auto, which now autocompacts near 400k tokens instead of 1m.");
        assert_eq!(notices(&thread).len(), 1);
        let mut fresh = a_claude_thread(1_000_000, 967_000);
        claude_told(&mut fresh, "This session is on auto, which now autocompacts near 400k tokens instead of 1m. ");
        assert_eq!(notices(&fresh), ["This session is on auto, which now autocompacts near 400k tokens instead of 1m."]);
        // A thread with no window yet, or no answer, says nothing.
        let mut new: Thread = a_claude_thread(1, 1);
        new.tokens = None;
        claude_said(&mut new, &said, Some("experiment"));
        assert!(notices(&new).is_empty());
        claude_said(&mut new, &Tokens::default(), Some("experiment"));
        assert_eq!(new.tokens.as_ref().and_then(|count| count.window), Some(400_000));
    }

    #[test]
    fn pi_keeps_a_models_own_reserve_before_the_plain_one() {
        let dir = tempfile_like::Dir::new();
        let (project, user) = (dir.0.join("project.json"), dir.0.join("user.json"));
        let files = [project.clone(), user.clone()];
        // Nothing said: Pi's own default.
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), PI_RESERVE);
        std::fs::write(&user, r#"{ "compaction": { "reserveTokens": 20000, "modelOverrides": { "openai/gpt-6": { "reserveTokens": 40000 } } } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-5")), 20_000);
        assert_eq!(pi_reserve_in(&files, None), 20_000);
        // The project's plain setting comes after the model's own entry in the user's, as in Pi.
        std::fs::write(&project, r#"{ "compaction": { "reserveTokens": 0 } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-5")), 0);
        std::fs::write(&project, r#"{ "compaction": { "modelOverrides": { "openai/gpt-6": { "keepRecentTokens": 1 } } } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
    }

    #[test]
    fn pi_reads_a_projects_settings_only_when_it_trusts_the_project() {
        let dir = tempfile_like::Dir::new();
        let (home, project) = (dir.0.join("pi-home"), dir.0.join("work").join("project"));
        std::fs::create_dir_all(project.join(".pi")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(project.join(".pi").join("settings.json"), r#"{ "compaction": { "reserveTokens": 4000 } }"#).unwrap();
        let cwd = project.to_string_lossy().into_owned();
        // Nobody said: not trusted, and the project's setting is not Pi's.
        assert!(!pi_trusts(&project, &home));
        assert_eq!(pi_reserve(&cwd, Some(&home), None), PI_RESERVE);
        // A folder above it trusted, as Pi saves it.
        let work = dir.0.join("work").real_path().unwrap();
        std::fs::write(home.join("trust.json"), json!({ work.to_string_lossy(): true }).to_string()).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 4000);
        // The nearest folder decides.
        let place = project.real_path().unwrap();
        std::fs::write(home.join("trust.json"), json!({ work.to_string_lossy(): true, place.to_string_lossy(): false }).to_string()).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), PI_RESERVE);
        // With no decision, the user's default.
        std::fs::remove_file(home.join("trust.json")).unwrap();
        std::fs::write(home.join("settings.json"), r#"{ "defaultProjectTrust": "always", "compaction": { "reserveTokens": 9000 } }"#).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 4000);
        std::fs::write(home.join("settings.json"), r#"{ "defaultProjectTrust": "ask", "compaction": { "reserveTokens": 9000 } }"#).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 9000);
        // With no folder of Pi's, nothing is read.
        assert_eq!(pi_reserve(&cwd, None, None), PI_RESERVE);
    }

    #[test]
    fn claude_codes_own_count_names_the_window_and_where_it_compacts() {
        let body = json!({ "totalTokens": 42_113, "maxTokens": 1_000_000, "rawMaxTokens": 1_000_000, "autoCompactThreshold": 967_000, "isAutoCompactEnabled": true,
            "categories": [
                { "name": "System prompt", "tokens": 2970, "kind": "used" },
                { "name": "System tools", "tokens": 16_055, "kind": "used" },
                { "name": "System tools (deferred)", "tokens": 20_636, "kind": "deferred", "isDeferred": true },
                { "name": "MCP tools", "tokens": 0, "kind": "used" },
                { "name": "Skills", "tokens": 6620, "kind": "used" },
                { "name": "Messages", "tokens": 16_355, "kind": "used" },
                { "name": "Autocompact buffer", "tokens": 33_000, "kind": "buffer" },
                { "name": "Free space", "tokens": 924_887, "kind": "free" } ] });
        assert_eq!(from_claude_report(&body), Some(Tokens { context: 42_113, window: Some(1_000_000), compacts_at: Some(967_000), ..Default::default() }));
        let parts = claude_parts(&body);
        let names: Vec<(&str, u64, &str)> = parts.iter().map(|part| (part.name.as_str(), part.tokens, part.kind.as_str())).collect();
        assert_eq!(names, [("Messages", 16_355, "used"), ("System tools", 16_055, "used"), ("Skills", 6620, "used"), ("System prompt", 2970, "used"), ("Autocompact buffer", 33_000, "buffer")]);
        // With compaction turned off, it does not compact anywhere.
        // A window set with /autocompact: Claude Code names it in both, and measures against it.
        let set = json!({ "totalTokens": 13_342, "maxTokens": 400_000, "rawMaxTokens": 400_000, "autoCompactThreshold": 367_000, "autocompactSource": "settings" });
        assert_eq!(from_claude_report(&set), Some(Tokens { context: 13_342, window: Some(400_000), compacts_at: Some(367_000), ..Default::default() }));
        let off = json!({ "totalTokens": 10, "maxTokens": 200_000, "autoCompactThreshold": 167_000, "isAutoCompactEnabled": false });
        assert_eq!(from_claude_report(&off).unwrap().compacts_at, None);
        // An older answer without a threshold gets Claude Code's buffer.
        assert_eq!(from_claude_report(&json!({ "totalTokens": 10, "maxTokens": 200_000 })).unwrap().compacts_at, Some(167_000));
        assert_eq!(from_claude_report(&json!({ "totalTokens": 10 })), None);
    }

    #[test]
    fn a_turns_result_names_the_window_of_the_model_it_ran_on() {
        let result = json!({ "modelUsage": {
            "claude-haiku-5-5": { "inputTokens": 4, "contextWindow": 200_000 },
            "claude-opus-5-5": { "inputTokens": 1000, "contextWindow": 1_000_000 } } });
        assert_eq!(claude_window(&result, Some("claude-haiku-5-5")), Some(200_000));
        assert_eq!(claude_window(&result, Some("claude-opus-5-5")), Some(1_000_000));
        // A model it does not list: the largest window, which is the main agent's.
        assert_eq!(claude_window(&result, Some("claude-sonnet-5-5")), Some(1_000_000));
        assert_eq!(claude_window(&json!({ "result": "done" }), None), None);
    }

    #[test]
    fn a_new_count_keeps_what_the_thread_used_and_a_new_model_brings_its_window() {
        let mut thread: Thread = serde_json::from_value(json!({ "id": "t", "projectId": "p", "title": "x", "agent": "codex", "sessionId": null,
            "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "idle",
            "tokens": { "input": 500, "cached": 100, "output": 50, "context": 400, "window": 258_400, "compactsAt": 244_800 } })).unwrap();
        keep(&mut thread, &Tokens { context: 42, ..Default::default() });
        assert_eq!(thread.tokens, Some(Tokens { input: 500, cached: 100, output: 50, context: 42, window: Some(258_400), compacts_at: Some(244_800) }));
        window_known(&mut thread, 200_000, Some(967_000));
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(200_000), None)));
        assert_eq!(compacted_note(Some(851_447), 42_113), "Conversation compacted: 42.1k tokens now, down from 851.4k.");
    }

    fn written(lines: &[String]) -> (tempfile_like::Dir, PathBuf) {
        let dir = tempfile_like::Dir::new();
        let path = dir.0.join("record.jsonl");
        let mut file = File::create(&path).unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        (dir, path)
    }

    /// A folder of its own for one test, removed afterwards.
    mod tempfile_like {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let path = std::env::temp_dir().join(format!("ruddy-context-{}", crate::model::new_id()));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn a_record_is_read_from_its_end_across_long_lines() {
        // Lines longer than a read, so the reading has to join them up.
        let big = "x".repeat(3 << 20);
        let lines: Vec<String> = (0..5).map(|n| json!({ "n": n, "pad": big }).to_string()).chain(["{\"n\":5}".to_string()]).collect();
        let (_dir, path) = written(&lines);
        let mut seen = Vec::new();
        lines_back(&path, |line| {
            seen.push(serde_json::from_str::<Value>(line).unwrap()["n"].as_u64().unwrap());
            false
        })
        .unwrap();
        assert_eq!(seen, [5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn claude_codes_record_says_its_last_count_and_a_compaction_after_it() {
        let reply = |used: u64, side: bool| json!({ "type": "assistant", "isSidechain": side, "message": { "model": "claude-opus-5-5",
            "usage": { "input_tokens": 2, "cache_read_input_tokens": used, "output_tokens": 10 } } }).to_string();
        let error = json!({ "type": "assistant", "isSidechain": false, "message": { "model": "<synthetic>", "usage": { "input_tokens": 0 } } }).to_string();
        let (_dir, path) = written(&[reply(1000, false), reply(5000, false), reply(9000, true), error.clone(), json!({ "type": "user" }).to_string()]);
        assert_eq!(claude_end(&path), Some(ClaudeEnd { used: Some(5002), model: Some("claude-opus-5-5".into()), compacted: false }));
        let compact = json!({ "type": "system", "subtype": "compact_boundary", "compactMetadata": { "preTokens": 5002, "postTokens": 800 } }).to_string();
        let (_dir, path) = written(&[reply(5000, false), compact]);
        assert_eq!(claude_end(&path), Some(ClaudeEnd { used: Some(5002), model: Some("claude-opus-5-5".into()), compacted: true }));
    }

    #[test]
    fn codexs_rollout_gives_the_thread_its_count() {
        let count = |last: u64| json!({ "type": "event_msg", "payload": { "type": "token_count", "info": {
            "total_token_usage": { "input_tokens": 93_447_268, "cached_input_tokens": 92_106_496, "output_tokens": 590_164 },
            "last_token_usage": { "input_tokens": last - 200, "output_tokens": 200, "total_tokens": last },
            "model_context_window": 258_400 } } }).to_string();
        let empty = json!({ "type": "event_msg", "payload": { "type": "token_count", "info": null } }).to_string();
        let (_dir, path) = written(&[count(152_024), count(202_271), empty, json!({ "type": "response_item" }).to_string()]);
        assert_eq!(codex_end(&path), Some(Tokens { input: 93_447_268, cached: 92_106_496, output: 590_164, context: 202_271, window: Some(258_400), compacts_at: Some(244_800) }));
    }

    #[test]
    fn pis_record_says_its_last_count_unless_it_compacted_since() {
        let reply = |total: u64, stop: &str| json!({ "type": "message", "message": { "role": "assistant", "provider": "openai-codex", "model": "gpt-6-astra",
            "stopReason": stop, "usage": { "input": 1, "output": 1, "cacheRead": 1, "cacheWrite": 0, "totalTokens": total } } }).to_string();
        let (_dir, path) = written(&[reply(30_000, "stop"), reply(36_650, "toolUse"), reply(99, "aborted"), json!({ "type": "message", "message": { "role": "user" } }).to_string()]);
        assert_eq!(pi_end(&path), Some((Some(36_650), Some("openai-codex/gpt-6-astra".into()))));
        let (_dir, path) = written(&[reply(36_650, "stop"), json!({ "type": "compaction", "tokensBefore": 36_650 }).to_string()]);
        assert_eq!(pi_end(&path), Some((None, None)));
    }

    /// Reads the records of the user's own sessions named in RUDDY_RECORDS ("agent:session,…"), and nothing else.
    #[test]
    #[ignore]
    fn the_users_own_records_are_read() {
        let Ok(named) = std::env::var("RUDDY_RECORDS") else { return };
        for one in named.split(',') {
            let (agent, session) = one.split_once(':').unwrap();
            match agent {
                "claude" => println!("claude {session}: {:?}", claude_record(session).and_then(|path| claude_end(&path))),
                "codex" => println!("codex {session}: {:?}", codex_record(session).and_then(|path| codex_end(&path))),
                "pi" => println!("pi {session}: {:?}", pi_record(session).and_then(|path| pi_end(&path))),
                _ => {}
            }
        }
        if named.contains("pi:") {
            let windows = pi_windows();
            println!("pi windows: {} models, openai-codex/gpt-6-astra = {:?}", windows.len(), windows.get("openai-codex/gpt-6-astra"));
        }
    }

    /// Gives counts to the threads in a copy of the user's saved state (RUDDY_STATE_COPY), from the
    /// agents' own records. Claude Code is asked once for a thread compacted since its last reply.
    #[test]
    #[ignore]
    fn the_users_threads_get_their_counts() {
        use crate::store::Store;
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        let Ok(copy) = std::env::var("RUDDY_STATE_COPY") else { return };
        let app = tauri::test::mock_app();
        let root = std::env::temp_dir().join(format!("ruddy-context-{}", crate::model::new_id()));
        app.manage(AppState {
            store: Mutex::new(Store::load(PathBuf::from(copy))),
            runs: Default::default(),
            dictation: Default::default(),
            attachments: root.join("attachments"),
            pictures: root.join("pictures"),
            outputs: root.join("outputs"),
            pane: Default::default(),
            browser: Default::default(),
        });
        let app = app.handle().clone();
        let started = Instant::now();
        backfill(app.clone());
        let wanted = |app: &AppHandle<tauri::test::MockRuntime>| app.state::<AppState>().store.lock().unwrap().data.threads.iter().filter(|t| t.tokens.as_ref().is_none_or(|c| c.window.is_none())).count();
        let before = wanted(&app);
        while started.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(500));
            if wanted(&app) < before && started.elapsed() > Duration::from_secs(8) {
                break;
            }
        }
        println!("took {:.1}s", started.elapsed().as_secs_f64());
        for thread in &app.state::<AppState>().store.lock().unwrap().data.threads {
            let count = thread.tokens.as_ref();
            let shown = count.and_then(|c| c.window.map(|w| format!("{} of {} ({}%), compacts at {:?}", runner::tokens(c.context), runner::tokens(w), (c.context as f64 / w as f64 * 100.0).round(), c.compacts_at.map(runner::tokens))));
            println!("{:6} {:42} {}", thread.agent, thread.title.chars().take(40).collect::<String>(), shown.unwrap_or_else(|| "no count".into()));
        }
    }

    #[test]
    fn a_window_said_for_a_model_serves_its_other_threads() {
        let thread = |agent: &str, model: &str, window: Option<u64>| -> Thread {
            serde_json::from_value(json!({ "id": "t", "projectId": "p", "title": "x", "agent": agent, "sessionId": null, "model": model,
                "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "idle",
                "tokens": window.map(|window| json!({ "input": 0, "output": 0, "context": 5, "window": window })) })).unwrap()
        };
        let threads = [thread("claude", "claude-opus-5-5", None), thread("codex", "claude-opus-5-5", Some(9)), thread("claude", "claude-opus-5-5", Some(1_000_000))];
        assert_eq!(known_window(&threads, "claude", "claude-opus-5-5"), Some(1_000_000));
        assert_eq!(known_window(&threads, "claude", "claude-haiku-5-5"), None);
    }
}
