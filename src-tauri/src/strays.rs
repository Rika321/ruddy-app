//! The agents Ruddy starts must not outlive it. When Ruddy ends without its own clean-up (a
//! crash, a force quit, `tauri dev` killing it to start a new build), Claude Code goes on with
//! its turn alone: it edits the project beside the run that later takes the thread over, it can
//! still drive the thread's team, and nobody reads what it says. Its input closing does not stop
//! it: Claude Code finishes the turn first.
//!
//! So each agent's process is written down while it runs (`running.json` in the app's data
//! folder), and:
//!
//! - a watcher, started as `ruddy-cli guard <file> <pid>`, waits for that Ruddy
//!   to go, however it goes, and then ends what the file names, with everything it started;
//! - when Ruddy starts, it ends what an earlier Ruddy left running: what the file names, and any
//!   Claude Code run of Ruddy's (its flags say so) that carries on one of Ruddy's sessions.
//!
//! A process is only ended once its Ruddy is gone from above it (launchd took it in), while it
//! still runs the program it was started as, and is still the process that was written down:
//! the same id, started at the same moment.
//!
//! A run's hidden browser goes with the server that drives it. A server that was killed leaves
//! its browser running, with launchd above it. That one is known by a switch of Ruddy's
//! (`browser/keeper.cjs`), and is ended too.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::process::{parent_id, CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// An agent's process, the program it was started as, and when it started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Started {
    pid: u32,
    program: String,
    /// As `ps` gives its start (`lstart`). Empty when `ps` could not say: the id and the
    /// program are then all that tell it.
    #[serde(default)]
    since: String,
}

struct Book {
    file: PathBuf,
    started: Vec<Started>,
}

/// Kept once `settle` has named its file. Until then (in tests, say) nothing is written down.
static BOOK: Mutex<Option<Book>> = Mutex::new(None);

/// The watcher. Held for as long as Ruddy runs: its input is a pipe only Ruddy writes to, which
/// closes when Ruddy goes.
static WATCHER: Mutex<Option<Child>> = Mutex::new(None);

/// Past this many, the processes that have ended are crossed off before the next is written down.
/// Only Claude Code's runs say when they end; the other agents' processes go when their input closes.
const TIDY_PAST: usize = 32;

/// How long a stray has to end once asked, before it is made to.
const PATIENCE: Duration = Duration::from_secs(3);

/// How often the watcher looks whether Ruddy is still there, besides hearing its input close.
const NOW_AND_THEN: Duration = Duration::from_secs(2);

/// What agents that end with their input (Codex) get to do so cleanly, before the watcher ends
/// them. Claude Code does not, and goes on for this long at most.
const GRACE: Duration = Duration::from_millis(300);

/// At startup: ends what an earlier Ruddy left running, and keeps the book in `file` from now on.
/// `sessions` are the agents' sessions Ruddy's threads carry on. What is found is asked to end
/// before this returns, so it cannot reach the app that is starting.
pub fn settle(file: PathBuf, sessions: &[String]) {
    let left = read(&file);
    let book = Book { file, started: Vec::new() };
    write(&book);
    *BOOK.lock().unwrap() = Some(book);

    let table = table();
    let sessions: HashSet<&str> = sessions.iter().map(String::as_str).collect();
    let mut roots = roots(&left, &table, None);
    roots.extend(left_runs(&sessions, &table));
    let found = below(roots, &table);
    if !found.is_empty() {
        eprintln!("ruddy: ending {} process(es) an earlier Ruddy left running: {found:?}", found.len());
        signal("-TERM", &found);
    }
    thread::spawn(move || {
        see_out(&found, &table);
        end_left_browsers(&[]);
    });
}

/// Starts the watcher using the bundled CLI and the file of running agents.
pub fn watch(exe: &Path, file: &Path) {
    let spawned = Command::new(exe)
        .arg("guard")
        .arg(file)
        .arg(std::process::id().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        // Not in the terminal's group: Ctrl-C there ends Ruddy, and the watcher has its work then.
        .process_group(0)
        .spawn();
    match spawned {
        Ok(child) => *WATCHER.lock().unwrap() = Some(child),
        Err(err) => eprintln!("ruddy: no watcher for the agents ({err}); what a killed Ruddy leaves is ended when it starts again"),
    }
}

/// The watcher itself, `ruddy-cli guard <file> <pid>`: waits for Ruddy (`pid`, its parent) to go,
/// then ends what the book in `file` names. Returns its exit code.
pub fn guard(args: &[String]) -> i32 {
    let (Some(file), Some(app)) = (args.first().map(PathBuf::from), args.get(1).and_then(|pid| pid.parse::<u32>().ok())) else {
        let _ = writeln!(io::stderr(), "Use: ruddy-cli guard <running.json> <pid of Ruddy>");
        return 2;
    };
    // Ruddy's end closes this input at once, however it ends.
    let (closed, heard) = mpsc::channel::<()>();
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = closed.send(());
    });
    // From when the input closed: launchd takes the watcher in a moment later.
    let mut since_closed: Option<Instant> = None;
    while parent_id() == app {
        match since_closed {
            None => {
                if !matches!(heard.recv_timeout(NOW_AND_THEN), Err(mpsc::RecvTimeoutError::Timeout)) {
                    since_closed = Some(Instant::now());
                }
            }
            // Closed, and Ruddy still there: someone else closed it. Back to looking now and then.
            Some(at) if at.elapsed() > Duration::from_secs(2) => thread::sleep(NOW_AND_THEN),
            Some(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
    thread::sleep(GRACE);
    let table = table();
    let found = below(roots(&read(&file), &table, Some(app)), &table);
    if !found.is_empty() {
        let _ = writeln!(io::stderr(), "ruddy-cli guard: Ruddy ({app}) is gone; ending what it left running: {found:?}");
        signal("-TERM", &found);
        see_out(&found, &table);
    }
    end_left_browsers(&[]);
    0
}

/// Writes down an agent's process as it starts.
pub fn started(child: &Child, program: &OsStr) {
    if BOOK.lock().unwrap().is_none() {
        return;
    }
    let pid = child.id();
    let since = processes(&["-p", &pid.to_string()]).remove(&pid).map(|process| process.since).unwrap_or_default();
    let mut book = BOOK.lock().unwrap();
    let Some(book) = book.as_mut() else { return };
    if book.started.len() >= TIDY_PAST {
        let running = table();
        // Nothing is crossed off on a listing that could not be read.
        if !running.is_empty() {
            book.started.retain(|entry| running.get(&entry.pid).is_some_and(|process| entry.since.is_empty() || process.since == entry.since));
        }
    }
    book.started.push(Started { pid, program: program.to_string_lossy().into_owned(), since });
    write(book);
}

/// Crosses an agent's process off once it has ended.
pub fn ended(pid: u32) {
    let mut book = BOOK.lock().unwrap();
    let Some(book) = book.as_mut() else { return };
    let before = book.started.len();
    book.started.retain(|entry| entry.pid != pid);
    if book.started.len() != before {
        write(book);
    }
}

fn read(file: &Path) -> Vec<Started> {
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write(book: &Book) {
    if let Some(dir) = book.file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = book.file.with_extension("json.tmp");
    if serde_json::to_vec(&book.started).ok().is_some_and(|bytes| fs::write(&tmp, bytes).is_ok()) {
        let _ = fs::rename(tmp, &book.file);
    }
}

/// A process as `ps` lists it.
#[derive(Clone, Debug, PartialEq)]
struct Process {
    ppid: u32,
    pgid: u32,
    /// When it started (`lstart`, in the C locale).
    since: String,
    command: String,
}

/// What a run started, as it was before the run was ended: Claude Code's commands in the
/// background lead process groups of their own, and live on when only it is ended.
pub struct Below {
    pids: Vec<u32>,
    before: HashMap<u32, Process>,
}

impl Below {
    /// Everything `pid` started, down every branch, without `pid` itself.
    pub fn of(pids: &[u32]) -> Self {
        let before = table();
        let pids = below(pids.to_vec(), &before).into_iter().filter(|pid| !pids.contains(pid)).collect();
        Self { pids, before }
    }

    /// Asks them to end, and makes those that do not after a while. Returns at once.
    pub fn end(self) {
        if self.pids.is_empty() {
            return;
        }
        signal("-TERM", &self.pids);
        thread::spawn(move || see_out(&self.pids, &self.before));
    }
}

/// Ends the hidden browsers whose server was killed, with everything they started, and removes
/// the profiles they leave behind. They are found by their switch, so `_servers` is not needed.
pub fn end_left_browsers(_servers: &[u32]) {
    let table = table();
    let left = left_browsers(&table);
    if left.is_empty() {
        return;
    }
    let found = below(left.iter().map(|(pid, _)| *pid).collect(), &table);
    let _ = writeln!(io::stderr(), "ruddy: ending a hidden browser whose server is gone: {found:?}");
    signal("-TERM", &found);
    see_out(&found, &table);
    for (_, profile) in left {
        let _ = fs::remove_dir_all(profile);
    }
}

/// The switch `keeper.cjs` gives each hidden browser, and the name the server gives its profile.
const BROWSER: &str = " --ruddy-browser=";
const PROFILE: &str = "playwright_chromiumdev_profile-";

/// The hidden browsers launchd took in, each with its profile's folder.
fn left_browsers(table: &HashMap<u32, Process>) -> Vec<(u32, PathBuf)> {
    let mut found: Vec<(u32, PathBuf)> = table
        .iter()
        .filter(|(_, process)| process.ppid == 1 && process.command.contains(BROWSER))
        .filter_map(|(&pid, process)| {
            // A folder's name may have a space: it ends where the next switch begins.
            let profile = PathBuf::from(process.command.split(" --user-data-dir=").nth(1)?.split(" --").next()?.trim());
            let made = profile.is_absolute() && profile.file_name().is_some_and(|name| name.to_string_lossy().starts_with(PROFILE));
            made.then_some((pid, profile))
        })
        .collect();
    found.sort_unstable();
    found
}

/// Whether `pid` runs.
pub fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 sends nothing; it only says whether the process is there.
    pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// What everything below `pid` holds in memory, in bytes. `None` when nothing runs below it.
pub fn weigh_below(pid: u32) -> Option<u64> {
    let mut found = children(pid);
    let mut at = 0;
    while at < found.len() {
        found.extend(children(found[at]));
        at += 1;
    }
    (!found.is_empty()).then(|| found.into_iter().map(footprint).sum())
}

/// The processes `pid` started that still run. Asked of the system itself: this is looked at
/// every few seconds, too often to start `ps` for it.
#[cfg(target_os = "macos")]
fn children(pid: u32) -> Vec<u32> {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return Vec::new() };
    let mut pids = [0 as libc::pid_t; 512];
    // SAFETY: the system fills at most the bytes it is told there are, and zeros stay where it does not.
    unsafe { libc::proc_listchildpids(pid, pids.as_mut_ptr().cast(), size_of_val(&pids) as libc::c_int) };
    pids.into_iter().filter(|pid| *pid > 1).map(|pid| pid as u32).collect()
}

/// What a process holds in memory, in bytes, as Activity Monitor counts it.
#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> u64 {
    // SAFETY: a plain struct of numbers, which the system fills for the version asked for.
    unsafe {
        let mut usage: libc::rusage_info_v0 = std::mem::zeroed();
        match libc::proc_pid_rusage(pid as libc::c_int, libc::RUSAGE_INFO_V0, (&raw mut usage).cast()) {
            0 => usage.ri_phys_footprint,
            _ => 0,
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn children(pid: u32) -> Vec<u32> {
    table().into_iter().filter(|(_, process)| process.ppid == pid).map(|(pid, _)| pid).collect()
}

/// A process's own share of memory, in bytes, as Linux counts it.
#[cfg(not(target_os = "macos"))]
fn footprint(pid: u32) -> u64 {
    let read = || fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?.lines().find_map(|line| line.strip_prefix("Pss:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    read().unwrap_or(0) * 1024
}

/// Every process now, by id.
fn table() -> HashMap<u32, Process> {
    processes(&["-ax"])
}

fn processes(which: &[&str]) -> HashMap<u32, Process> {
    let listed = Command::new("/bin/ps")
        .args(which)
        // Whole command lines: a session's id comes late in a Claude Code run's.
        .args(["-ww", "-o", "pid=,ppid=,pgid=,lstart=,command="])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(out) = listed else { return HashMap::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(row).collect()
}

/// One line of `ps -o pid=,ppid=,pgid=,lstart=,command=`: the start is five words, and the
/// command keeps its spaces.
fn row(line: &str) -> Option<(u32, Process)> {
    let mut rest = line;
    let mut words = Vec::with_capacity(8);
    for _ in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        words.push(&rest[..end]);
        rest = &rest[end..];
    }
    let process = Process {
        ppid: words[1].parse().ok()?,
        pgid: words[2].parse().ok()?,
        since: words[3..8].join(" "),
        command: rest.trim().to_string(),
    };
    Some((words[0].parse().ok()?, process))
}

/// The processes written down that are strays now: still the process that was written down,
/// with its Ruddy gone from above it. launchd took it in, or, for the watcher, it is still on
/// its way there from `gone`, the Ruddy that just ended.
fn roots(left: &[Started], table: &HashMap<u32, Process>, gone: Option<u32>) -> Vec<u32> {
    left.iter()
        .filter(|entry| {
            table.get(&entry.pid).is_some_and(|process| {
                (process.ppid == 1 || Some(process.ppid) == gone)
                    && process.command.contains(&entry.program)
                    && (entry.since.is_empty() || process.since == entry.since)
            })
        })
        .map(|entry| entry.pid)
        .collect()
}

/// Claude Code runs of Ruddy's that launchd took in, carrying on one of `sessions`: left by a
/// Ruddy that wrote nothing down, or that went before it could.
fn left_runs(sessions: &HashSet<&str>, table: &HashMap<u32, Process>) -> Vec<u32> {
    let mut found: Vec<u32> = table
        .iter()
        .filter(|(_, process)| process.ppid == 1 && is_ruddys_run(&process.command))
        .filter(|(_, process)| resumed(&process.command).is_some_and(|session| sessions.contains(session)))
        .map(|(&pid, _)| pid)
        .collect();
    found.sort_unstable();
    found
}

/// The flags Ruddy starts each Claude Code turn with (`runner.rs`).
fn is_ruddys_run(command: &str) -> bool {
    command.contains(" -p ") && command.contains("--input-format stream-json") && command.contains("--permission-prompt-tool stdio")
}

/// The session a Claude Code command line carries on.
fn resumed(command: &str) -> Option<&str> {
    command.split_whitespace().skip_while(|word| *word != "--resume").nth(1)
}

/// `roots`, and what they started, down every branch, with the members of any process group one
/// of them leads (a shell's jobs, after the shell has gone).
fn below(roots: Vec<u32>, table: &HashMap<u32, Process>) -> Vec<u32> {
    let me = std::process::id();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut found: Vec<u32> = roots.into_iter().filter(|pid| *pid > 1 && *pid != me && seen.insert(*pid)).collect();
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        let leads = table.get(&parent).is_some_and(|process| process.pgid == parent);
        let mut under: Vec<u32> = table
            .iter()
            .filter(|(pid, process)| **pid > 1 && **pid != me && (process.ppid == parent || (leads && process.pgid == parent)))
            .map(|(&pid, _)| pid)
            .collect();
        under.sort_unstable();
        for pid in under {
            if seen.insert(pid) {
                found.push(pid);
            }
        }
        at += 1;
    }
    found
}

/// Waits for `found`, asked to end, to be gone, and makes those that are not after a while.
/// `before` is what they were, so an id that ended and was taken again is not touched.
fn see_out(found: &[u32], before: &HashMap<u32, Process>) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let now = table();
        let alive: Vec<u32> = found
            .iter()
            .copied()
            .filter(|pid| now.get(pid).zip(before.get(pid)).is_some_and(|(now, then)| now.since == then.since && now.command == then.command))
            .collect();
        if alive.is_empty() {
            return;
        }
        if Instant::now() >= deadline {
            // A process that was paused never takes its turn to stop: it is made to.
            let _ = writeln!(io::stderr(), "ruddy: made {alive:?} end, {PATIENCE:?} after asking");
            signal("-KILL", &alive);
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn signal(which: &str, pids: &[u32]) {
    if pids.is_empty() {
        return;
    }
    let _ = Command::new("/bin/kill").arg(which).args(pids.iter().map(u32::to_string)).stderr(Stdio::null()).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pid: u32, program: &str) -> Started {
        Started { pid, program: program.into(), since: String::new() }
    }

    fn process(ppid: u32, pgid: u32, command: &str) -> Process {
        Process { ppid, pgid, since: "Wed Dec 2 09:41:25 2026".into(), command: command.into() }
    }

    #[test]
    fn a_line_of_ps_keeps_the_spaces_of_its_command() {
        assert_eq!(
            row("  412     1   412 Wed Dec  2 09:41:25 2026     /Users/me/Library/Application Support/x/claude -p --resume a"),
            Some((412, Process { ppid: 1, pgid: 412, since: "Wed Dec 2 09:41:25 2026".into(), command: "/Users/me/Library/Application Support/x/claude -p --resume a".into() }))
        );
        assert_eq!(row("  7 1 7 Wed Dec 2 09:41:25 2026").map(|(_, p)| p.command), Some(String::new()));
        assert_eq!(row("PID PPID PGID STARTED COMMAND"), None);
        assert_eq!(row("  7 1 7 Wed"), None);
    }

    #[test]
    fn the_table_has_this_process_as_ps_names_it() {
        let me = std::process::id();
        let mine = table().remove(&me).expect("this process is listed");
        assert_eq!(mine.ppid, parent_id());
        assert_eq!(mine.since.split(' ').count(), 5, "{mine:?}");
        assert_eq!(processes(&["-p", &me.to_string()]).remove(&me), Some(mine));
    }

    #[test]
    fn only_strays_of_the_same_program_are_ended_with_all_they_started() {
        let table: HashMap<u32, Process> = [
            (10, process(1, 900, "/bin/claude -p --resume s")),
            (11, process(10, 900, "/bin/zsh -c render")),
            (12, process(11, 900, "ffmpeg -i a")),
            (13, process(10, 900, "node mcp")),
            // A shell leading a group of its own, and a job of it that outlived it.
            (14, process(10, 14, "/bin/zsh -c 'sleep 9 &'")),
            (15, process(1, 14, "sleep 9")),
            // Its Ruddy still runs.
            (20, process(500, 900, "/bin/claude -p")),
            (21, process(20, 900, "/bin/zsh -c ls")),
            // The id was taken by another program since.
            (30, process(1, 30, "/usr/sbin/cfprefsd agent")),
            // The same program, started at another moment than the one written down.
            (40, process(1, 40, "/bin/claude -p")),
            // In the group the agents share with Ruddy, which none of them leads.
            (500, process(1, 900, "/Applications/Ruddy")),
            (900, process(1, 900, "npm run tauri dev")),
        ]
        .into_iter()
        .collect();
        let mut other_moment = entry(40, "/bin/claude");
        other_moment.since = "Tue Dec 1 09:41:25 2026".into();
        let mut same_moment = entry(10, "/bin/claude");
        same_moment.since = "Wed Dec 2 09:41:25 2026".into();
        let left = [same_moment, entry(20, "/bin/claude"), entry(30, "/bin/claude"), other_moment, entry(50, "/bin/claude")];
        assert_eq!(below(roots(&left, &table, None), &table), vec![10, 11, 13, 14, 12, 15]);
        // The watcher also takes those its Ruddy, 500, still shows above them as it goes.
        assert_eq!(below(roots(&left, &table, Some(500)), &table), vec![10, 20, 11, 13, 14, 21, 12, 15]);
    }

    #[test]
    fn a_hidden_browser_is_a_stray_once_its_server_is_gone() {
        let chrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --headless";
        let profile = "--user-data-dir=/var/folders/a b/T/playwright_chromiumdev_profile-x1 --remote-debugging-pipe";
        let table: HashMap<u32, Process> = [
            (10, process(1, 10, &format!("{chrome} --ruddy-browser=t1 {profile} --no-startup-window"))),
            (11, process(10, 10, "/Applications/Google Chrome.app/Helper --type=renderer")),
            // Its server still runs.
            (20, process(500, 20, &format!("{chrome} --ruddy-browser=t2 {profile}"))),
            // Someone else's, and the user's own Chrome.
            (30, process(1, 30, &format!("{chrome} {profile}"))),
            (40, process(1, 40, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")),
            // A profile that is not one the server made is never removed.
            (50, process(1, 50, &format!("{chrome} --ruddy-browser=t3 --user-data-dir=/Users/me/Library/Chrome"))),
        ]
        .into_iter()
        .collect();
        assert_eq!(left_browsers(&table), [(10, PathBuf::from("/var/folders/a b/T/playwright_chromiumdev_profile-x1"))]);
    }

    #[test]
    fn what_runs_below_a_process_is_weighed() {
        let mut shell = Command::new("/bin/sh").args(["-c", "sleep 30 & sleep 30 & wait"]).stderr(Stdio::null()).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while children(shell.id()).len() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        let under = children(shell.id());
        assert_eq!(under.len(), 2);
        // Two `sleep`s hold little, but not nothing.
        assert!(alive(shell.id()) && weigh_below(shell.id()).is_some_and(|bytes| bytes > 0), "{:?}", weigh_below(shell.id()));
        signal("-KILL", &under);
        let _ = shell.wait();
        assert!(!alive(shell.id()) && weigh_below(shell.id()).is_none());
    }

    #[test]
    fn a_left_run_is_known_by_its_flags_and_a_session_of_ruddys() {
        let run = "/Users/me/.local/bin/claude -p --input-format stream-json --output-format stream-json --verbose --permission-prompt-tool stdio --model opus --mcp-config {\"a\": 1} --resume";
        let table: HashMap<u32, Process> = [
            (10, process(1, 900, &format!("{run} s1"))),
            (11, process(10, 900, "/bin/zsh -c render")),
            // A session that is not one of Ruddy's threads'.
            (20, process(1, 900, &format!("{run} other"))),
            // Ruddy's session, carried on by someone in a terminal.
            (30, process(1, 30, "claude --resume s1")),
            // Ruddy's run with Ruddy still above it.
            (40, process(500, 900, &format!("{run} s1"))),
            // A first turn names no session.
            (50, process(1, 900, "/Users/me/.local/bin/claude -p --input-format stream-json --permission-prompt-tool stdio")),
        ]
        .into_iter()
        .collect();
        let sessions: HashSet<&str> = ["s1", "s2"].into_iter().collect();
        assert_eq!(left_runs(&sessions, &table), vec![10]);
        assert_eq!(resumed(&format!("{run} s1 --fork-session")), Some("s1"));
        assert_eq!(resumed("claude -p"), None);
    }

    /// A shell whose parent is gone, as an agent is when its Ruddy was killed, with a child of its own.
    /// Its id and its child's.
    fn a_stray() -> (u32, u32) {
        // The outer shell prints the inner one's id and ends at once: launchd takes the inner one in.
        let out = Command::new("/bin/sh")
            .args(["-c", "/bin/sh -c 'sleep 300 & wait' >/dev/null 2>&1 & echo $!"])
            .output()
            .unwrap();
        let stray: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let now = table();
            let child = now.iter().find(|(_, process)| process.ppid == stray).map(|(&child, _)| child);
            if let Some(child) = child.filter(|_| now.get(&stray).is_some_and(|process| process.ppid == 1)) {
                return (stray, child);
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("the stray shell did not start its sleep with launchd above it");
    }

    fn gone(pids: &[u32], within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            let now = table();
            if !pids.iter().any(|pid| now.contains_key(pid)) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// The book as Ruddy uses it: nothing before startup, then what an earlier Ruddy left is
    /// ended, and each run is written down and crossed off. One test, since the book is shared.
    #[test]
    fn the_book_is_kept_from_startup() {
        let child = Command::new("/usr/bin/true").spawn().unwrap();
        started(&child, OsStr::new("/usr/bin/true"));
        assert!(BOOK.lock().unwrap().is_none(), "nothing is written down before startup");

        let (stray, sleeper) = a_stray();
        let since = table().remove(&stray).unwrap().since;
        // Another stray, of the same program, but not the process that was written down.
        let (other, other_sleeper) = a_stray();
        let dir = std::env::temp_dir().join(format!("ruddy-strays-{}", std::process::id()));
        let file = dir.join("running.json");
        fs::create_dir_all(&dir).unwrap();
        let mut not_it = entry(other, "/bin/sh");
        not_it.since = "Mon Jan 1 00:00:00 2024".into();
        fs::write(&file, serde_json::to_vec(&[Started { since, ..entry(stray, "/bin/sh") }, not_it]).unwrap()).unwrap();

        settle(file.clone(), &[]);
        // Other tests may write their agents down from here on: only the last Ruddy's are looked for.
        let listed = || -> Vec<Started> { serde_json::from_slice(&fs::read(&file).unwrap()).unwrap() };
        assert!(!listed().iter().any(|started| started.pid == stray || started.pid == other), "the last Ruddy's list is taken");
        assert!(gone(&[stray, sleeper], Duration::from_secs(8)), "what it left running is ended");
        assert!(table().contains_key(&other) && table().contains_key(&other_sleeper), "a process started at another moment is spared");
        signal("-KILL", &[other, other_sleeper]);

        let mut run = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        started(&run, OsStr::new("/bin/sleep"));
        let written = listed().into_iter().find(|started| started.pid == run.id()).expect("the run is written down");
        assert_eq!(written.program, "/bin/sleep");
        assert_eq!(written.since.split(' ').count(), 5, "{written:?}");
        let _ = run.kill();
        let _ = run.wait();
        ended(run.id());
        assert!(!listed().iter().any(|started| started.pid == run.id()));
        let _ = child.wait_with_output();
        *BOOK.lock().unwrap() = None;
        let _ = fs::remove_dir_all(&dir);
    }

    /// The file an app run by `an_app_that_is_killed` writes what it started to.
    const REPORT: &str = "RUDDY_STRAYS_REPORT";

    /// Ruddy as far as this goes: keeps its book, starts its watcher, and starts an agent that
    /// starts a command: a stand-in, or with RUDDY_STRAYS_CLAUDE real Claude Code on a cheap
    /// model, asked to run a command that waits. Writes the agent's id and its command's to the file in
    /// RUDDY_STRAYS_REPORT, then waits to be killed. Run by the tests below as a process of its own.
    #[test]
    #[ignore = "is the app the tests below kill"]
    fn an_app_that_is_killed() {
        let Ok(report) = std::env::var(REPORT) else { return };
        let dir = PathBuf::from(&report).with_extension("data");
        let book = dir.join("running.json");
        settle(book.clone(), &[]);
        watch(&crate::cli_path(), &book);
        let me = std::process::id();
        let (agent, command) = if std::env::var("RUDDY_STRAYS_CLAUDE").is_ok() {
            let (app, root) = crate::e2e::app_with_a_project();
            let options = crate::model::RunOptions { mode: Some("bypassPermissions".into()), effort: Some("low".into()), ..Default::default() };
            crate::dispatch(
                &app,
                "p",
                "Use the Bash tool to run exactly this command, in the foreground, and wait for it to finish: python3 -I -c 'import time; time.sleep(271)'",
                crate::Choice::New,
                options,
                Vec::new(),
            )
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                let now = table();
                let claude = now.iter().find(|(_, p)| p.ppid == me && is_ruddys_run(&p.command)).map(|(&pid, _)| pid);
                if let Some(claude) = claude {
                    let tree = below(vec![claude], &now);
                    if let Some(sleep) = tree.iter().copied().find(|pid| now[pid].command.contains("time.sleep(271)") && !now[pid].command.contains(" -c -l ")) {
                        // The test that kills this app removes its folder.
                        fs::write(PathBuf::from(&report).with_extension("root"), root.to_string_lossy().as_bytes()).unwrap();
                        break (claude, sleep);
                    }
                }
                assert!(Instant::now() < deadline, "Claude Code did not run the command");
                thread::sleep(Duration::from_millis(200));
            }
        } else {
            // Like an agent: its input is a pipe from Ruddy, and it waits on a command it started.
            let mut agent = Command::new("/bin/sh").args(["-c", "sleep 272 & wait"]).stdin(Stdio::piped()).spawn().unwrap();
            started(&agent, OsStr::new("/bin/sh"));
            let deadline = Instant::now() + Duration::from_secs(5);
            let sleep = loop {
                let child = table().iter().find(|(_, p)| p.ppid == agent.id()).map(|(&pid, _)| pid);
                if let Some(child) = child {
                    break child;
                }
                assert!(Instant::now() < deadline, "the stand-in did not start its command");
                thread::sleep(Duration::from_millis(50));
            };
            let pid = agent.id();
            std::mem::forget(agent.stdin.take());
            std::mem::forget(agent);
            (pid, sleep)
        };
        let watcher = WATCHER.lock().unwrap().as_ref().unwrap().id();
        fs::write(&report, format!("{agent} {command} {watcher}")).unwrap();
        thread::sleep(Duration::from_secs(300));
    }

    /// Kills the app above, as `tauri dev` does when it starts a new build, and checks that its
    /// agent, the command the agent was running and the watcher are all gone soon after.
    fn kill_the_app_and_look(claude: bool) {
        let report = std::env::temp_dir().join(format!("ruddy-strays-app-{}-{}", std::process::id(), claude));
        let _ = fs::remove_file(&report);
        let mut app = Command::new(std::env::current_exe().unwrap());
        app.args(["strays::tests::an_app_that_is_killed", "--exact", "--ignored", "--nocapture"]).env(REPORT, &report);
        if claude {
            app.env("RUDDY_STRAYS_CLAUDE", "1");
        }
        let mut app = app.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(if claude { 150 } else { 30 });
        let (agent, command, watcher) = loop {
            let words: Vec<u32> = fs::read_to_string(&report).unwrap_or_default().split(' ').filter_map(|w| w.parse().ok()).collect();
            if let [agent, command, watcher] = words[..] {
                break (agent, command, watcher);
            }
            assert!(Instant::now() < deadline && matches!(app.try_wait(), Ok(None)), "the app did not start its agent");
            thread::sleep(Duration::from_millis(200));
        };
        let now = table();
        assert_eq!(now[&agent].ppid, app.id(), "the agent is the app's");
        assert_eq!(now[&watcher].ppid, app.id(), "the watcher is the app's");
        assert!(now[&watcher].command.contains(" guard "), "{:?}", now[&watcher]);
        assert_eq!(now[&watcher].pgid, watcher, "the watcher is in a group of its own");

        let killed = Instant::now();
        app.kill().unwrap();
        let _ = app.wait();
        // When each was last seen.
        let mut seen = [(agent, "agent", Duration::ZERO), (command, "its command", Duration::ZERO), (watcher, "watcher", Duration::ZERO)];
        let ended = loop {
            let now = table();
            let mut left = false;
            for (pid, _, at) in &mut seen {
                if now.contains_key(pid) {
                    *at = killed.elapsed();
                    left = true;
                }
            }
            if !left || killed.elapsed() > Duration::from_secs(6) {
                break !left;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let took: Vec<String> = seen.iter().map(|(_, what, at)| format!("{what} {} ms", at.as_millis())).collect();
        if !ended {
            signal("-KILL", &[agent, command, watcher]);
        }
        if let Ok(root) = fs::read_to_string(report.with_extension("root")) {
            let _ = fs::remove_dir_all(root);
            let _ = fs::remove_file(report.with_extension("root"));
        }
        let _ = fs::remove_file(&report);
        let _ = fs::remove_dir_all(report.with_extension("data"));
        assert!(ended, "the agent ({agent}), its command ({command}) or the watcher ({watcher}) outlived the app");
        eprintln!("last seen after the app was killed: {}", took.join(", "));
    }

    #[test]
    fn the_watcher_ends_a_killed_apps_agent_and_its_command() {
        kill_the_app_and_look(false);
    }

    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn the_watcher_ends_a_killed_apps_claude_code_run_and_its_command() {
        kill_the_app_and_look(true);
    }

    /// The watcher of an app that ends as it should has nothing to do, and goes with it.
    #[test]
    fn the_watcher_goes_with_its_app() {
        let report = std::env::temp_dir().join(format!("ruddy-strays-quiet-{}", std::process::id()));
        // An app whose agent ended before it did, and that writes its watcher's id and quits.
        let script = format!(
            "'{}' guard '{}' $$ </dev/null & echo $! > '{}'; sleep 1",
            crate::cli_path().display(),
            report.with_extension("json").display(),
            report.display()
        );
        let mut app = Command::new("/bin/sh").args(["-c", &script]).spawn().unwrap();
        let _ = app.wait();
        let watcher: u32 = fs::read_to_string(&report).unwrap().trim().parse().unwrap();
        assert!(gone(&[watcher], Duration::from_secs(4)), "the watcher outlived its app");
        let _ = fs::remove_file(&report);
    }
}
