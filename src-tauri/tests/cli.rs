use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn run(binary: &str, args: &[&str], home: &Path) -> Output {
    let mut child = Command::new(binary)
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{binary} {args:?} stayed open");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn manager_commands_exit_without_starting_the_desktop() {
    let home = std::env::temp_dir().join(format!("ruddy-cli-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&home).unwrap();
    let cli = env!("CARGO_BIN_EXE_ruddy-cli");
    let desktop = env!("CARGO_BIN_EXE_ruddy");
    for (binary, args, code) in [
        (cli, &[][..], 2),
        (cli, &["--help"], 0),
        (cli, &["--version"], 0),
        (cli, &["swarm", "--help"], 0),
        (cli, &["swarm"], 2),
        // The older name, which threads told before the rename still call.
        (cli, &["team", "--help"], 0),
        (cli, &["team"], 2),
        (cli, &["unknown"], 2),
        (desktop, &["--help"], 0),
        (desktop, &["unknown"], 2),
    ] {
        let output = run(binary, args, &home);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{binary} {args:?}: {output:?}"
        );
        assert!(!output.stdout.is_empty() || !output.stderr.is_empty());
    }
    assert!(
        !home
            .join("Library/Application Support/dev.ruddy.desktop")
            .exists()
    );
    assert!(!home.join("data/dev.ruddy.desktop").exists());
    std::fs::remove_dir_all(home).unwrap();
}

/// `team` is the older name of `swarm`: both print the same help and hand a call to the app alike.
#[test]
fn swarm_and_its_older_name_team_do_the_same() {
    let home = std::env::temp_dir().join(format!("ruddy-cli-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&home).unwrap();
    let cli = env!("CARGO_BIN_EXE_ruddy-cli");
    let said = |args: &[&str]| {
        let output = run(cli, args, &home);
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let help = said(&["swarm", "--help"]);
    assert!(
        help.1
            .starts_with("Usage: ruddy-cli swarm <pass> <command> [args...]\n"),
        "{help:?}"
    );
    assert_eq!(said(&["team", "--help"]), help);
    // A pass of no running app: the call is read, and finds nobody to answer it.
    let call = said(&["swarm", "nobody00abc", "list"]);
    assert_eq!(call.0, Some(3), "{call:?}");
    assert!(call.2.starts_with("Ruddy is not running"), "{call:?}");
    assert_eq!(said(&["team", "nobody00abc", "list"]), call);
    assert!(
        said(&["--help"])
            .1
            .starts_with("Usage: ruddy-cli swarm <pass>")
    );
    std::fs::remove_dir_all(home).unwrap();
}
