//! The commit card's git, when Ruddy runs it here rather than asking the thread's agent:
//! commit the files ticked, push, open a pull request, and undo a commit not pushed yet.
//! Only the files ticked go in: other threads' work in the same folder stays as it is,
//! staged or not.

use crate::{agents, git};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Component, Path};
use std::process::Stdio;

/// Where the branch stands, for the review's foot.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchState {
    /// The branch it pushes to, e.g. `origin/main`; None before its first push.
    pub upstream: Option<String>,
    /// Commits on no remote yet: what Push would send.
    pub ahead: u32,
    /// The remote a push goes to; None when the repository has none.
    pub remote: Option<String>,
    /// The repository's main branch, e.g. `main`.
    pub main: Option<String>,
    /// The last commit, while it is on no remote and can still be undone.
    pub last: Option<LastCommit>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastCommit {
    pub hash: String,
    pub subject: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: u32,
    pub url: String,
    /// OPEN, CLOSED or MERGED, as GitHub has it.
    pub state: String,
}

/// Runs git, and on failure gives what it said, so a hook or a push turned down shows why.
fn run(dir: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    run_program("git", dir, args, input)
}

fn run_program(program: &str, dir: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
    let mut command = crate::sys::command(program);
    if program == "git" {
        command.args(["-c", "core.quotepath=off", "--literal-pathspecs"]);
    }
    let mut child = command
        .args(args)
        .current_dir(dir)
        .env("PATH", agents::child_path())
        // Never wait on a prompt no one will see.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                match program {
                    "gh" => "Opening a pull request needs the GitHub CLI, gh. Install it and sign in with `gh auth login`.".to_string(),
                    _ => format!("Could not find {program}."),
                }
            } else {
                format!("Could not run {program}: {err}")
            }
        })?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(text.as_bytes()).map_err(|err| err.to_string())?;
    }
    let output = child.wait_with_output().map_err(|err| err.to_string())?;
    let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() {
        return Ok(out);
    }
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let said = if err.is_empty() { out } else { err };
    Err(if said.is_empty() { format!("{program} {} failed.", args.first().unwrap_or(&"")) } else { said })
}

fn ok(dir: &str, args: &[&str]) -> Option<String> {
    run(dir, args, None).ok().filter(|out| !out.is_empty())
}

pub fn state(dir: &str) -> BranchState {
    let upstream = ok(dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]);
    let remotes = ok(dir, &["remote"]).unwrap_or_default();
    let remotes: Vec<&str> = remotes.lines().collect();
    let remote = upstream
        .as_deref()
        .and_then(|up| up.split_once('/').map(|(remote, _)| remote.to_string()))
        .or_else(|| remotes.iter().find(|r| **r == "origin").or(remotes.first()).map(|r| r.to_string()));
    let has_head = ok(dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_some();
    let ahead = if !has_head {
        0
    } else if remote.is_some() {
        ok(dir, &["rev-list", "--count", "HEAD", "--not", "--remotes"]).and_then(|n| n.parse().ok()).unwrap_or(0)
    } else {
        0
    };
    let main = ok(dir, &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"])
        .and_then(|name| name.split_once('/').map(|(_, branch)| branch.to_string()))
        .or_else(|| {
            ["main", "master"]
                .into_iter()
                .find(|name| ok(dir, &["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")]).is_some())
                .map(str::to_string)
        });
    // Undoing a commit is safe while no remote has it, and there is one before it.
    let undoable = has_head
        && ok(dir, &["rev-parse", "--verify", "-q", "HEAD~1"]).is_some()
        && (remote.is_none() || ahead > 0);
    let last = undoable
        .then(|| ok(dir, &["log", "-1", "--format=%h%x00%s"]))
        .flatten()
        .and_then(|line| line.split_once('\0').map(|(hash, subject)| LastCommit { hash: hash.into(), subject: subject.into() }));
    BranchState { upstream, ahead, remote, main, last }
}

/// A path from the project folder that stays inside it.
fn checked(path: &str) -> Result<&str, String> {
    let p = Path::new(path);
    if path.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!("{path} is not a file in the project."));
    }
    Ok(path)
}

/// Commits `paths` (with both sides of a rename) and nothing else, on a new branch first
/// when `branch` is given. Gives the new commit's short hash.
pub fn commit(dir: &str, paths: &[String], message: &str, branch: Option<&str>) -> Result<String, String> {
    if paths.is_empty() {
        return Err("No files are ticked.".into());
    }
    if message.trim().is_empty() {
        return Err("The commit needs a message.".into());
    }
    let paths = paths.iter().map(|p| checked(p)).collect::<Result<Vec<_>, _>>()?;
    let Some(name) = branch else {
        return commit_here(dir, &paths, message);
    };
    run(dir, &["check-ref-format", "--branch", name], None).map_err(|_| format!("{name} cannot be a branch name."))?;
    // A name taken already gets a number: router-rules-2.
    let taken = |name: &str| ok(dir, &["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")]).is_some();
    let name = (1..100)
        .map(|n| if n == 1 { name.to_string() } else { format!("{name}-{n}") })
        .find(|name| !taken(name))
        .ok_or_else(|| format!("Too many branches are called {name}."))?;
    let was = ok(dir, &["branch", "--show-current"]);
    run(dir, &["switch", "-c", &name], None)?;
    let made = commit_here(dir, &paths, message);
    // Turned down (a hook, say): back where it was, with no empty branch left behind.
    if made.is_err() {
        if let Some(was) = was {
            if run(dir, &["switch", &was], None).is_ok() {
                let _ = run(dir, &["branch", "-D", &name], None);
            }
        }
    }
    made
}

fn commit_here(dir: &str, paths: &[&str], message: &str) -> Result<String, String> {
    // A path gone from the folder and the index (a rename staged with `git mv`) is staged
    // already, and git add would turn it down.
    let mut listed = vec!["ls-files", "-z", "--"];
    listed.extend(paths.iter().copied());
    let indexed = run(dir, &listed, None)?;
    let indexed: Vec<&str> = indexed.split('\0').collect();
    let to_add: Vec<&str> =
        paths.iter().copied().filter(|p| indexed.contains(p) || Path::new(dir).join(p).symlink_metadata().is_ok()).collect();
    if !to_add.is_empty() {
        let mut add = vec!["add", "-A", "--"];
        add.extend(to_add);
        run(dir, &add, None)?;
    }
    let mut commit = vec!["commit", "--only", "-F", "-", "--"];
    commit.extend(paths.iter().copied());
    run(dir, &commit, Some(message))?;
    run(dir, &["rev-parse", "--short", "HEAD"], None)
}

/// Pushes the branch, setting where it goes on its first push.
pub fn push(dir: &str) -> Result<(), String> {
    let state = state(dir);
    if state.upstream.is_some() {
        return run(dir, &["push"], None).map(drop);
    }
    let remote = state.remote.ok_or("This repository has no remote to push to.")?;
    run(dir, &["push", "-u", &remote, "HEAD"], None).map(drop)
}

/// Opens a pull request for the branch with gh, titled from its commits. Gives its address.
pub fn create_pr(dir: &str) -> Result<String, String> {
    let out = run_program("gh", dir, &["pr", "create", "--fill"], None)?;
    Ok(out.lines().rev().find(|l| l.starts_with("http")).unwrap_or(out.as_str()).trim().to_string())
}

/// The branch's pull request, if it has one and gh can tell.
pub fn pr(dir: &str) -> Option<PullRequest> {
    let out = run_program("gh", dir, &["pr", "view", "--json", "number,url,state"], None).ok()?;
    serde_json::from_str(&out).ok()
}

/// Takes back the commit the card made, `hash`, while it is still the last one and no remote
/// has it: its changes stay, ready to commit again. Gives its message, for the box.
pub fn undo(dir: &str, hash: &str) -> Result<String, String> {
    let head = ok(dir, &["rev-parse", "HEAD"]);
    let made = ok(dir, &["rev-parse", "--verify", "-q", &format!("{hash}^{{commit}}")]);
    if head.is_none() || head != made {
        return Err("Another commit came after it, so it was left as it is.".into());
    }
    if state(dir).last.is_none() {
        return Err("That commit is pushed already, or it is the first one.".into());
    }
    let message = run(dir, &["log", "-1", "--format=%B"], None)?;
    run(dir, &["reset", "--soft", "HEAD~1"], None)?;
    Ok(message.trim().to_string())
}

/// Whether `dir` is where git works: checked before every step.
pub fn repo(dir: &str) -> Result<(), String> {
    match git::git(dir, &["rev-parse", "--is-inside-work-tree"]) {
        Some(out) if out.trim() == "true" => Ok(()),
        _ => Err("This project is not a git repository.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn repo_with(files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-commit-{}-{}", std::process::id(), crate::model::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        sh(&dir, &["init", "-q", "-b", "main"]);
        sh(&dir, &["config", "user.email", "t@example.com"]);
        sh(&dir, &["config", "user.name", "T"]);
        for (path, text) in files {
            std::fs::write(dir.join(path), text).unwrap();
        }
        sh(&dir, &["add", "."]);
        sh(&dir, &["commit", "-qm", "first"]);
        dir
    }

    #[test]
    fn commits_only_the_files_ticked() {
        let dir = repo_with(&[("a.txt", "a\n"), ("b.txt", "b\n"), ("gone.txt", "g\n"), ("old.txt", "o\n")]);
        let d = dir.to_str().unwrap();
        std::fs::write(dir.join("a.txt"), "mine\n").unwrap();
        std::fs::write(dir.join("b.txt"), "theirs\n").unwrap();
        std::fs::write(dir.join("new file.txt"), "new\n").unwrap();
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        // Another thread's staged work stays staged and out of the commit.
        sh(&dir, &["add", "b.txt"]);
        let paths: Vec<String> = ["a.txt", "new file.txt", "gone.txt"].map(String::from).to_vec();
        let hash = commit(d, &paths, "Mine\n\nThe body.", None).unwrap();
        assert!(!hash.is_empty());
        let mut changed: Vec<String> = sh(&dir, &["show", "--name-only", "--format=", "HEAD"]).lines().map(String::from).collect();
        changed.sort();
        assert_eq!(changed, ["a.txt", "gone.txt", "new file.txt"]);
        assert_eq!(sh(&dir, &["log", "-1", "--format=%B"]), "Mine\n\nThe body.");
        assert_eq!(sh(&dir, &["diff", "--cached", "--name-only"]), "b.txt");
        // No remote: nothing to push, and the commit can be taken back.
        let state = state(d);
        assert_eq!(state.remote, None);
        assert_eq!(state.main.as_deref(), Some("main"));
        assert_eq!(state.last.as_ref().map(|l| l.subject.as_str()), Some("Mine"));
        assert!(undo(d, "HEAD~1").is_err(), "only the last commit is taken back");
        assert_eq!(undo(d, &hash).unwrap(), "Mine\n\nThe body.");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "mine\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rename_goes_in_whole_and_a_new_branch_first() {
        let dir = repo_with(&[("old.txt", "same\n")]);
        let d = dir.to_str().unwrap();
        sh(&dir, &["mv", "old.txt", "new.txt"]);
        let paths: Vec<String> = ["new.txt", "old.txt"].map(String::from).to_vec();
        commit(d, &paths, "Rename", Some("rename-it")).unwrap();
        assert_eq!(sh(&dir, &["branch", "--show-current"]), "rename-it");
        assert_eq!(sh(&dir, &["status", "--porcelain"]), "");
        assert!(commit(d, &paths, "x", Some("bad..name")).is_err());
        // The same name again: it gets a number.
        sh(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("again.txt"), "again\n").unwrap();
        commit(d, &["again.txt".to_string()], "Again", Some("rename-it")).unwrap();
        assert_eq!(sh(&dir, &["branch", "--show-current"]), "rename-it-2");
        // A commit turned down leaves no branch behind.
        sh(&dir, &["switch", "-q", "main"]);
        std::fs::write(dir.join("hooked.txt"), "x\n").unwrap();
        let hooks = dir.join(".git/hooks/pre-commit");
        std::fs::write(&hooks, "#!/bin/sh\necho no thanks >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hooks, std::fs::Permissions::from_mode(0o755)).unwrap();
            let err = commit(d, &["hooked.txt".to_string()], "Hooked", Some("hooked")).unwrap_err();
            assert!(err.contains("no thanks"), "{err}");
            assert_eq!(sh(&dir, &["branch", "--show-current"]), "main");
            assert_eq!(sh(&dir, &["branch", "--list", "hooked"]), "");
        }
        assert!(commit(d, &["../out.txt".to_string()], "x", None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pushes_and_counts_what_is_not_pushed() {
        let dir = repo_with(&[("a.txt", "a\n")]);
        let d = dir.to_str().unwrap();
        let remote = dir.with_extension("remote.git");
        sh(&dir, &["init", "-q", "--bare", remote.to_str().unwrap()]);
        sh(&dir, &["remote", "add", "origin", remote.to_str().unwrap()]);
        assert_eq!(state(d).ahead, 1);
        push(d).unwrap();
        let pushed = state(d);
        assert_eq!(pushed.upstream.as_deref(), Some("origin/main"));
        assert_eq!(pushed.ahead, 0);
        assert!(pushed.last.is_none(), "a pushed commit cannot be undone");
        std::fs::write(dir.join("a.txt"), "more\n").unwrap();
        commit(d, &["a.txt".to_string()], "More", None).unwrap();
        assert_eq!(state(d).ahead, 1);
        push(d).unwrap();
        assert_eq!(state(d).ahead, 0);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(remote);
    }
}
