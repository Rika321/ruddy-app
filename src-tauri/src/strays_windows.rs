//! The agents Ruddy starts must not outlive it (see `strays.rs` for why). On Windows the system
//! does this itself: each agent's process goes into one job object that ends everything in it
//! when its last handle closes, and only Ruddy holds that handle. Ruddy's end closes it, however
//! Ruddy ends (a crash and Task Manager's End task too), and what an agent started after it
//! went in is in the job as well. So there is no watcher and nothing to find at startup.
//!
//! What Ruddy opens for the user (a browser, File Explorer, a terminal) is not put in the job,
//! and stays open after Ruddy quits.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{self, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
};

/// `STILL_ACTIVE`: the exit code of a process that has not ended.
const STILL_ACTIVE: u32 = 259;

/// The job every agent goes into. Its handle is never closed while Ruddy runs.
struct Job(HANDLE);
// SAFETY: a job handle may be used from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

static JOB: OnceLock<Option<Job>> = OnceLock::new();

/// The job, made the first time it is needed.
fn job() -> Option<HANDLE> {
    JOB.get_or_init(|| {
        // SAFETY: a nameless job with default security; the limits are set before anything goes in.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                eprintln!("ruddy: no job for the agents ({}); they may outlive Ruddy", io::Error::last_os_error());
                return None;
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            // Ends what is in it with the last handle; and a process in it may still start one
            // outside it on purpose (CREATE_BREAKAWAY_FROM_JOB), as a browser it opens may.
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 {
                eprintln!("ruddy: the agents' job has no limits ({}); they may outlive Ruddy", io::Error::last_os_error());
                CloseHandle(job);
                return None;
            }
            Some(Job(job))
        }
    })
    .as_ref()
    .map(|job| job.0)
}

/// At startup. An earlier Ruddy's agents ended with it: nothing is left to find.
pub fn settle(_file: PathBuf, _sessions: &[String]) {
    let _ = job();
}

/// No watcher on Windows: the job does its work.
pub fn watch(_exe: &Path, _file: &Path) {}

/// `ruddy-cli guard`, which only macOS uses.
pub fn guard(_args: &[String]) -> i32 {
    let _ = writeln!(io::stderr(), "ruddy-cli guard is for macOS: on Windows, Ruddy's agents end with it by themselves.");
    2
}

/// Puts an agent's process in the job as it starts. What it starts from then on goes in too.
pub fn started(child: &Child, _program: &OsStr) {
    let Some(job) = job() else { return };
    // SAFETY: the child's handle is open for as long as `child` is.
    let put = unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
    if put == 0 {
        eprintln!("ruddy: process {} is not in the agents' job ({})", child.id(), io::Error::last_os_error());
    }
}

/// Nothing to cross off: the job forgets a process when it ends.
pub fn ended(_pid: u32) {}

/// A process as the system lists it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Process {
    ppid: u32,
    /// When it started, in 100 ns steps since 1601. Zero when it could not be read.
    since: u64,
}

/// What a run started, as it was before the run was ended: Claude Code's commands in the
/// background would live on, in the job, until Ruddy quits.
pub struct Below {
    pids: Vec<u32>,
    before: HashMap<u32, Process>,
}

impl Below {
    /// Everything `pids` started, down every branch, without `pids` themselves.
    pub fn of(pids: &[u32]) -> Self {
        let before = table();
        let pids = below(pids, &before).into_iter().filter(|pid| !pids.contains(pid)).collect();
        Self { pids, before }
    }

    /// Ends them. Windows has no way to ask a process to end: they are made to.
    pub fn end(self) {
        end(&self.pids, &self.before);
    }
}

/// Ends everything `pid` started, down every branch, without `pid` itself.
pub fn end_below(pid: u32) {
    Below::of(&[pid]).end();
}

/// Ends the hidden browsers of servers that were killed. Windows still knows who started a
/// process once its parent has ended, so they are found below the ids of their servers.
pub fn end_left_browsers(servers: &[u32]) {
    if !servers.is_empty() {
        Below::of(servers).end();
    }
}

/// What everything below `pid` holds in memory, in bytes. `None` when nothing runs below it.
pub fn weigh_below(pid: u32) -> Option<u64> {
    let below = Below::of(&[pid]).pids;
    (!below.is_empty()).then(|| below.into_iter().map(private_bytes).sum())
}

/// The memory a process has to itself, in bytes, or zero.
fn private_bytes(pid: u32) -> u64 {
    // SAFETY: a handle only to read its memory counters, closed before returning. The longer
    // struct begins with the shorter one the call is declared with, and says how long it is.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return 0;
        }
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let read = K32GetProcessMemoryInfo(handle, (&raw mut counters).cast(), size);
        CloseHandle(handle);
        if read == 0 { 0 } else { counters.PrivateUsage as u64 }
    }
}

/// Whether `pid` runs.
pub fn alive(pid: u32) -> bool {
    // SAFETY: a handle only to read the exit code, closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let read = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        read != 0 && code == STILL_ACTIVE
    }
}

/// Whether a process runs whose program is called `name` (`ScreenClippingHost.exe`).
pub fn running(name: &str) -> bool {
    let mut found = false;
    // SAFETY: a snapshot read and closed here; each entry is a plain struct.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more && !found {
            let end = entry.szExeFile.iter().position(|unit| *unit == 0).unwrap_or(entry.szExeFile.len());
            found = String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(name);
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    found
}

/// Every process now, by id, with its parent and when it started.
fn table() -> HashMap<u32, Process> {
    let mut found = HashMap::new();
    // SAFETY: a snapshot read and closed here; each entry is a plain struct.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            found.insert(entry.th32ProcessID, Process { ppid: entry.th32ParentProcessID, since: 0 });
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    for (pid, process) in found.iter_mut() {
        process.since = started_at(*pid);
    }
    found
}

/// When `pid` started, or zero.
fn started_at(pid: u32) -> u64 {
    // SAFETY: a handle only to read its times, closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return 0;
        }
        let (mut created, mut exited, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed(), zeroed());
        let read = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user);
        CloseHandle(handle);
        if read == 0 {
            return 0;
        }
        (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
    }
}

/// `roots`, and what they started, down every branch. Windows keeps a process's parent id after
/// the parent ends, and may give that id to a new process: a child counts only if it started
/// after the parent did.
fn below(roots: &[u32], table: &HashMap<u32, Process>) -> Vec<u32> {
    let me = std::process::id();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut found: Vec<u32> = roots.iter().copied().filter(|pid| *pid > 4 && *pid != me && seen.insert(*pid)).collect();
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        let parent_since = table.get(&parent).map_or(0, |process| process.since);
        let mut under: Vec<u32> = table
            .iter()
            .filter(|(pid, process)| {
                **pid > 4 && **pid != me && **pid != parent && process.ppid == parent && (parent_since == 0 || process.since == 0 || process.since >= parent_since)
            })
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

/// Ends `pids`, each only if it is still the process `before` names.
fn end(pids: &[u32], before: &HashMap<u32, Process>) {
    for &pid in pids {
        let then = before.get(&pid).map_or(0, |process| process.since);
        // SAFETY: a handle only to end the process, closed before the next.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                continue;
            }
            let mut created: FILETIME = zeroed();
            let (mut exited, mut kernel, mut user): (FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed());
            let now = if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0 {
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
            } else {
                0
            };
            if then == 0 || now == 0 || now == then {
                TerminateProcess(handle, 1);
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    fn gone(pid: u32, within: Duration) -> bool {
        let until = Instant::now() + within;
        while alive(pid) {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// A PowerShell that starts a long `ping` and says its number, then waits.
    fn a_shell_with_a_child() -> (Child, u32) {
        let mut shell = crate::sys::command(crate::sys::system32("WindowsPowerShell\\v1.0\\powershell.exe"));
        shell
            .args(["-NoProfile", "-Command", "$p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; Write-Output $p.Id; Start-Sleep 300"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = shell.spawn().unwrap();
        let below = said_number(&mut child);
        (child, below)
    }

    /// The first line of `child`'s output that is a number. PowerShell may put an empty line out first.
    pub(crate) fn said_number(child: &mut Child) -> u32 {
        let mut reader = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut said = Vec::new();
        loop {
            let mut line = String::new();
            if std::io::BufRead::read_line(&mut reader, &mut line).unwrap() == 0 || said.len() > 20 {
                panic!("no number in {said:?}");
            }
            if let Ok(number) = line.trim().parse() {
                return number;
            }
            said.push(line);
        }
    }

    #[test]
    fn the_table_has_this_process_and_its_parent() {
        let table = table();
        let me = table.get(&std::process::id()).expect("this test's own process");
        assert!(me.since > 0);
        assert_ne!(me.ppid, 0);
    }

    #[test]
    fn below_ends_what_a_run_started_and_not_the_run() {
        let (mut child, below) = a_shell_with_a_child();
        Below::of(&[child.id()]).end();
        assert!(gone(below, Duration::from_secs(10)), "the child should be gone");
        assert!(matches!(child.try_wait(), Ok(None)), "the run itself is ended by its own kill");
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_child_that_started_before_its_parent_is_not_its() {
        let table = HashMap::from([
            (100, Process { ppid: 1, since: 50 }),
            (200, Process { ppid: 100, since: 60 }),
            // Its parent id was 100 before 100 was given to the process above.
            (300, Process { ppid: 100, since: 40 }),
            (400, Process { ppid: 200, since: 70 }),
        ]);
        assert_eq!(below(&[100], &table), [100, 200, 400]);
    }

    /// The job ends an agent and what it started when its last handle closes, as it does when
    /// Ruddy ends. Run in a process of its own: the test binary is the "Ruddy" here.
    #[test]
    fn the_job_ends_agents_with_ruddy() {
        if std::env::var_os("RUDDY_JOB_CHILD").is_some() {
            let (child, below) = a_shell_with_a_child();
            started(&child, OsStr::new("powershell"));
            // The test runner may have put its own words on the line already.
            println!("\nPIDS {} {below}", child.id());
            std::mem::forget(child);
            // Ends with everything still running; the job's handle closes with this process.
            std::process::exit(0);
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "strays::tests::the_job_ends_agents_with_ruddy", "--nocapture", "--test-threads=1"])
            .env("RUDDY_JOB_CHILD", "1")
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let line = said.lines().find_map(|line| line.strip_prefix("PIDS ")).unwrap_or_else(|| panic!("no numbers in {said:?}"));
        let pids: Vec<u32> = line.split_whitespace().map(|word| word.parse().unwrap()).collect();
        assert_eq!(pids.len(), 2, "{said:?}");
        for pid in pids {
            assert!(gone(pid, Duration::from_secs(10)), "{pid} outlived its Ruddy");
        }
    }
}
