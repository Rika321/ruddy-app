//! Claude Code runs against a stand-in for its CLI: a shell script put first on PATH, for what the
//! real one does too seldom to test on. It gives a turn up with an error when a message is sent to
//! be taken at once; a second run starts on a thread whose process is still there; it goes before
//! it reads a long prompt. Each case runs in a test process of its own, since PATH is the process's.

use crate::sys::RealPath;
use crate::e2e::{app_with_a_project, current, last_reply, settled};
use crate::model::{new_id, BackgroundState, FollowUp, Item, RunOptions, Status, Thread, ToolState};
use crate::runner::{self, Message, StartArgs};
use crate::{dispatch, dispatch_as, Choice, How};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Runtime};

/// Names the case a test process runs, with the stand-in first on its PATH.
const CASE: &str = "RUDDY_STAND_IN_CASE";

/// What every stand-in does first: reads the prompt, says which session it is, and starts on it.
const BEGIN: &str = r#"#!/bin/sh
uuid() { printf '%s' "$1" | sed -n 's/.*"uuid":"\([^"]*\)".*/\1/p'; }
lifecycle() { echo "{\"type\":\"command_lifecycle\",\"command_uuid\":\"$(uuid "$1")\",\"state\":\"$2\"}"; }
say() { echo "{\"type\":\"assistant\",\"message\":{\"id\":\"$1\",\"role\":\"assistant\",\"model\":\"stand-in\",\"content\":[{\"type\":\"text\",\"text\":\"$2\"}]},\"parent_tool_use_id\":null,\"session_id\":\"stand-in\",\"uuid\":\"$1\"}"; }
result() { echo "{\"type\":\"result\",\"subtype\":\"$1\",\"is_error\":$2,\"result\":\"$3\",\"session_id\":\"stand-in\"}"; }
IFS= read -r first
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
lifecycle "$first" started
"#;

/// Gives its turn up for the next message with an error result, as Claude Code 2.1.326 did once
/// for a message sent now, then takes that message up a moment later and answers it.
const GIVES_UP_WITH_AN_ERROR: &str = r#"say m1 "Here is the start of a long list"
IFS= read -r second
result error_during_execution true ""
lifecycle "$first" cancelled
sleep 1
lifecycle "$second" started
say m2 forty-two
result success false forty-two
lifecycle "$second" completed
cat >/dev/null
"#;

/// What a stand-in says of a command it left running in the background (its step, the list, its
/// start, the step's answer), and of its end, as Claude Code 2.1.326 says them.
const LEFT_RUNNING: &str = r#"init() { echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'; }
left() {
  echo '{"type":"assistant","message":{"id":"m0","role":"assistant","model":"stand-in","content":[{"type":"tool_use","id":"toolu_bg1","name":"Bash","input":{"command":"sleep 30; echo tests done","description":"Wait for the tests","run_in_background":true}}]},"parent_tool_use_id":null,"session_id":"stand-in","uuid":"m0"}'
  echo '{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"bg1","task_type":"local_bash","description":"Wait for the tests"}]}'
  echo '{"type":"system","subtype":"task_started","task_id":"bg1","tool_use_id":"toolu_bg1","description":"Wait for the tests","is_backgrounded":true,"task_type":"local_bash"}'
  echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_bg1","content":"Command running in background with ID: bg1."}]},"parent_tool_use_id":null,"session_id":"stand-in","uuid":"u0"}'
}
over() {
  echo '{"type":"system","subtype":"task_notification","task_id":"bg1","status":"'"${1:-completed}"'"}'
  echo '{"type":"system","subtype":"background_tasks_changed","tasks":[]}'
}
"#;

/// What a stand-in says of a long command it waits on in a step (the step, its start as a task,
/// its end, the step's answer), as Claude Code 2.1.326 says them.
const ON_A_LONG_STEP: &str = r#"step() {
  echo '{"type":"assistant","message":{"id":"s'"$1"'","role":"assistant","model":"stand-in","content":[{"type":"tool_use","id":"toolu_long'"$1"'","name":"Bash","input":{"command":"sleep 600; echo rendered","description":"Render the long clip","timeout":960000}}]},"parent_tool_use_id":null,"session_id":"stand-in","uuid":"s'"$1"'"}'
  echo '{"type":"system","subtype":"task_started","task_id":"fg'"$1"'","tool_use_id":"toolu_long'"$1"'","description":"Render the long clip","is_backgrounded":false,"task_type":"local_bash"}'
}
ended() { echo '{"type":"system","subtype":"task_notification","task_id":"fg'"$1"'","tool_use_id":"toolu_long'"$1"'","status":"completed"}'; }
answer() { echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_long'"$1"'","content":"'"$2"'"}]},"parent_tool_use_id":null,"session_id":"stand-in","uuid":"a'"$1"'"}'; }
"#;

/// Stays on a long command until it is asked to leave it running in the background, as Claude
/// Code 2.1.326 does: a message is read only between steps. Then it takes the message, ends its
/// turn, and says so in a turn of its own when the command is over.
const LEAVES_ITS_STEP_WHEN_ASKED: &str = r#"step 1
got=; asked=
while IFS= read -r line; do
  case "$line" in
    *'"type":"user"'*) got=1; second=$line; lifecycle "$second" queued;;
    *'"background_tasks"'*'"tool_use_id":"toolu_long1"'*) asked=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p'); break;;
  esac
done
if [ -z "$got" ] || [ -z "$asked" ]; then say m9 "never asked"; result success false x; exit 0; fi
echo '{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"fg1","task_type":"local_bash","description":"Render the long clip"}]}'
echo '{"type":"system","subtype":"task_updated","task_id":"fg1","patch":{"is_backgrounded":true}}'
echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$asked\",\"response\":{\"backgrounded\":true}}}"
answer 1 "Command was manually backgrounded by user with ID: fg1."
lifecycle "$second" started
say m2 forty-two
result success false forty-two
lifecycle "$second" completed
sleep 1
ended 1
echo '{"type":"system","subtype":"background_tasks_changed","tasks":[]}'
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
say m3 "the long command is done"
result success false done
cat >/dev/null
"#;

/// On a long command when `/compact` comes to be taken now: once asked to leave the command
/// running, it ends its turn, runs the command of its own (the conversation is shortened), says
/// how full it is when asked, and tells of the command's end in a turn of its own, as Claude
/// Code 2.1.326 does.
const COMPACTS_NOW: &str = r#"step 1
got=; asked=
while IFS= read -r line; do
  case "$line" in
    *'"background_tasks"'*'"tool_use_id":"toolu_long1"'*) asked=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p'); break;;
    *'"type":"user"'*)
      case "$line" in *'/compact'*) case "$line" in *'"priority":"now"'*) got=1; second=$line; lifecycle "$second" queued;; esac;; esac;;
  esac
done
if [ -z "$got" ] || [ -z "$asked" ]; then say m9 "never asked"; result success false x; exit 0; fi
echo '{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"fg1","task_type":"local_bash","description":"Render the long clip"}]}'
echo '{"type":"system","subtype":"task_updated","task_id":"fg1","patch":{"is_backgrounded":true}}'
echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$asked\",\"response\":{\"backgrounded\":true}}}"
answer 1 "Command was manually backgrounded by user with ID: fg1."
result success false ""
lifecycle "$first" cancelled
lifecycle "$second" started
echo '{"type":"system","subtype":"status","status":"compacting"}'
sleep 1
echo '{"type":"system","subtype":"status","status":null,"compact_result":"success"}'
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
echo '{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":39032,"post_tokens":8666}}'
result success false ""
lifecycle "$second" completed
told=0
while [ "$told" -lt 2 ] && IFS= read -r line; do
  case "$line" in *'"get_context_usage"'*)
    id=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
    echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{\"totalTokens\":8666,\"maxTokens\":200000,\"autoCompactThreshold\":167000}}}"
    told=$((told + 1));;
  esac
done
sleep 1
ended 1
echo '{"type":"system","subtype":"background_tasks_changed","tasks":[]}'
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
say m3 "the long command is done"
result success false done
cat >/dev/null
"#;

/// Its command ends by itself a second after the message, which it takes then. It is on another
/// long command when the moment a message waits for a step is over, and says if it was asked to
/// leave that one.
const ENDS_ITS_STEP_ITSELF: &str = r#"step 1
while IFS= read -r line; do case "$line" in *'"type":"user"'*) second=$line; break;; esac; done
lifecycle "$second" queued
log=$(mktemp); cat > "$log" &
sleep 1
ended 1
answer 1 rendered
lifecycle "$second" started
step 2
sleep 4
if grep -q background_tasks "$log"; then say m8 "asked to leave a step"; fi
rm -f "$log"
ended 2
answer 2 rendered
say m2 forty-two
result success false forty-two
lifecycle "$second" completed
"#;

/// Stays on its command for five seconds whatever comes, and says if it was asked to leave it.
const STAYS_ON_ITS_STEP: &str = r#"step 1
while IFS= read -r line; do case "$line" in *'"type":"user"'*) second=$line; break;; esac; done
lifecycle "$second" queued
log=$(mktemp); cat > "$log" &
sleep 5
if grep -q background_tasks "$log"; then say m8 "asked to leave a step"; fi
rm -f "$log"
ended 1
answer 1 rendered
lifecycle "$second" started
say m2 forty-two
result success false forty-two
lifecycle "$second" completed
"#;

/// Leaves a command running and ends its turn, as Claude Code 2.1.326 does. The next message, with
/// another model picked, is a turn of its own; when the command is over it tells the agent in another.
const WAITS_ON_A_COMMAND: &str = r#"left
say m1 started
result success false started
lifecycle "$first" completed
got=; model=
while IFS= read -r line; do
  case "$line" in
    *'"set_model"'*) model=$(printf '%s' "$line" | sed -n 's/.*"model":"\([^"]*\)".*/\1/p');;
    *'"type":"user"'*) got=1; second=$line; break;;
  esac
done
if [ -z "$got" ]; then say m9 "never got the message"; result success false x; exit 0; fi
lifecycle "$second" started
init
say m2 "four, on ${model:-the same model}"
result success false four
lifecycle "$second" completed
sleep 1
over
init
say m3 "the background command is done"
result success false done
cat >/dev/null
"#;

/// Its command ends, and it begins no turn to say so: it waits for its input to close.
const SAYS_NOTHING_AFTER: &str = r#"left
say m1 started
result success false started
lifecycle "$first" completed
sleep 1
over
cat >/dev/null
"#;

/// Leaves a command running, and stops it when asked to (`stop_task`), saying nothing more.
const STOPS_WHEN_ASKED: &str = r#"left
say m1 started
result success false started
lifecycle "$first" completed
while IFS= read -r line; do case "$line" in *'"stop_task"'*) break;; esac; done
over stopped
cat >/dev/null
"#;

/// Ends its turn a moment after it leaves a command running, and takes the message that comes then.
const ENDS_A_MOMENT_LATER: &str = r#"left
say m1 "starting it"
sleep 2
result success false started
lifecycle "$first" completed
while IFS= read -r line; do case "$line" in *'"type":"user"'*) second=$line; break;; esac; done
lifecycle "$second" started
init
say m2 four
result success false four
lifecycle "$second" completed
over
cat >/dev/null
"#;

/// Leaves a command running, counts what it read for its reply, then compacts in the next turn
/// and says how full it is now when asked at that turn's end, as Claude Code 2.1.326 does.
const COMPACTS_WHILE_IT_WAITS: &str = r#"left
echo '{"type":"assistant","message":{"id":"m1","role":"assistant","model":"stand-in","content":[{"type":"text","text":"started"}],"usage":{"input_tokens":52000,"output_tokens":5}},"parent_tool_use_id":null,"session_id":"stand-in","uuid":"m1"}'
result success false started
lifecycle "$first" completed
while IFS= read -r line; do case "$line" in *'"type":"user"'*) second=$line; break;; esac; done
lifecycle "$second" started
init
echo '{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":52000}}'
result success false ""
lifecycle "$second" completed
while IFS= read -r line; do
  case "$line" in *'"get_context_usage"'*)
    id=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
    echo "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{\"totalTokens\":9100,\"maxTokens\":200000,\"autoCompactThreshold\":167000}}}"
    break;;
  esac
done
cat >/dev/null
"#;

/// Starts a real command that leads a process group of its own, as Claude Code's shells do, and
/// works on until it is ended.
const STARTS_A_REAL_ONE: &str = r#"python3 -I -c 'import os; os.setpgrp(); os.execvp("sleep", ["sleep", "3471"])' &
left
say m1 "on it"
cat >/dev/null
"#;

/// Works until its input closes.
const KEEPS_AT_IT: &str = r#"say m1 "Working on it"
cat >/dev/null
result success false done
"#;

/// Goes at once, saying why, without reading the prompt.
/// Compacts when `/compact` comes, as Claude Code 2.1.326 does, and takes a message written
/// meanwhile when the compacting is done. One written to be taken at once makes it give the
/// compacting up ("Compaction canceled."), as the real one does. A message before that is answered.
const COMPACTS_WHILE_A_MESSAGE_COMES: &str = r#"case "$first" in
  *'/compact'*) ;;
  *) say m0 hello; result success false hello; lifecycle "$first" completed; cat >/dev/null; exit 0;;
esac
echo '{"type":"system","subtype":"status","status":"compacting"}'
IFS= read -r second
lifecycle "$second" queued
case "$second" in *'"priority":"now"'*)
  echo '{"type":"system","subtype":"status","status":null}'
  echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
  say m1 "Compaction canceled."
  result success false ""
  lifecycle "$first" cancelled
  lifecycle "$second" started
  say m2 forty-two
  result success false forty-two
  lifecycle "$second" completed
  cat >/dev/null
  exit 0;;
esac
sleep 1
echo '{"type":"system","subtype":"status","status":null}'
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
echo '{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":37750,"post_tokens":8240}}'
result success false ""
lifecycle "$first" completed
lifecycle "$second" started
echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
say m3 forty-two
result success false forty-two
lifecycle "$second" completed
cat >/dev/null
"#;

/// Answers every message it reads, and writes each as it came into `told.jsonl` in its folder.
const TELLS: &str = r#"#!/bin/sh
n=0
while IFS= read -r line; do
  case "$line" in *'"type":"user"'*) ;; *) continue ;; esac
  n=$((n+1))
  printf '%s\n' "$line" >> told.jsonl
  echo '{"type":"system","subtype":"init","session_id":"stand-in","model":"stand-in"}'
  echo "{\"type\":\"assistant\",\"message\":{\"id\":\"m$n\",\"role\":\"assistant\",\"model\":\"stand-in\",\"content\":[{\"type\":\"text\",\"text\":\"heard\"}]},\"parent_tool_use_id\":null,\"session_id\":\"stand-in\",\"uuid\":\"m$n-$$\"}"
  echo '{"type":"result","subtype":"success","is_error":false,"result":"heard","session_id":"stand-in"}'
done
"#;

/// Keeps its sessions as Claude Code does (a record for each, by its id, once it has begun) and is
/// on a command until it is asked to give its turn up, which ends the command, as Claude Code
/// 2.1.356 does. What it was started with and told is written down in its folder. Words in the
/// first message change that: "silent" never says a word and keeps no record, "deaf" does not
/// listen, "slow" takes a second to give up. Carried on, or told "answer", it answers.
const STOPPABLE: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> args.txt
sid=; resumed=; before=
for word in "$@"; do
  case "$before" in --session-id) sid=$word ;; --resume) sid=$word; resumed=yes ;; esac
  before=$word
done
record="$CLAUDE_CONFIG_DIR/projects/p/$sid.jsonl"
if [ -n "$resumed" ] && [ ! -f "$record" ]; then
  echo '{"type":"result","subtype":"error_during_execution","session_id":"'"$sid"'","is_error":true,"errors":["No conversation found with session ID: '"$sid"'"],"startup_failure_reason":"resume_target_not_found","uuid":"r0"}'
  exit 1
fi
IFS= read -r first
printf '%s\n' "$first" >> told.jsonl
if [ "$(wc -l < args.txt)" -eq 1 ]; then case "$first" in *silent*) IFS= read -r asked; exit 1 ;; esac; fi
mkdir -p "$CLAUDE_CONFIG_DIR/projects/p" && touch "$record"
uuid=$(printf '%s' "$first" | sed -n 's/.*"uuid":"\([^"]*\)".*/\1/p')
echo '{"type":"system","subtype":"init","session_id":"'"$sid"'","model":"stand-in"}'
echo '{"type":"command_lifecycle","command_uuid":"'"$uuid"'","state":"started"}'
result() { echo '{"type":"result","subtype":"'"$1"'","is_error":'"$2"',"result":"'"$3"'","session_id":"'"$sid"'"}'; }
case "$resumed$first" in yes*|*answer*)
  echo '{"type":"assistant","message":{"id":"m'$$'","role":"assistant","model":"stand-in","content":[{"type":"text","text":"heard"}]},"parent_tool_use_id":null,"session_id":"'"$sid"'","uuid":"m'$$'"}'
  result success false heard
  cat >/dev/null
  exit 0 ;;
esac
# The command it is on, in a process group of its own, as Claude Code starts its commands.
for_long=$(printf '%s' "$first" | sed -n 's/.*sleep \([0-9]*\).*/\1/p')
python3 -I -c 'import os, sys; os.setpgrp(); os.execvp("sleep", ["sleep", sys.argv[1]])' "$for_long" &
command=$!
echo '{"type":"assistant","message":{"id":"s1","role":"assistant","model":"stand-in","content":[{"type":"tool_use","id":"toolu_s1","name":"Bash","input":{"command":"npm test"}}]},"parent_tool_use_id":null,"session_id":"'"$sid"'","uuid":"s1"}'
while IFS= read -r line; do
  case "$line" in *'"subtype":"interrupt"'*) ;; *) continue ;; esac
  case "$first" in *deaf*) continue ;; *slow*) sleep 1 ;; esac
  asked=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
  kill "$command"
  echo '{"type":"control_response","response":{"subtype":"success","request_id":"'"$asked"'","response":{"still_queued":[]}}}'
  echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_s1","is_error":true,"content":"The user does not want to proceed with this tool use."}]},"parent_tool_use_id":null,"session_id":"'"$sid"'","uuid":"a1"}'
  result error_during_execution true ""
  cat >/dev/null
  exit 1
done
"#;

const GOES_AT_ONCE: &str = "#!/bin/sh\necho 'No message found with message.uuid of: e66b5f89' >&2\nexit 1\n";

/// Runs `case` in a test process of its own, with `script` as Claude Code.
fn with_stand_in(case: &str, script: &str) {
    let dir = std::env::temp_dir().join(format!("ruddy-stand-in-{}", new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let claude = dir.join("claude");
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());
    let out = crate::sys::command(std::env::current_exe().unwrap())
        .args(["e2e_runs::case", "--exact", "--ignored", "--nocapture"])
        .env(CASE, case)
        .env("PATH", path)
        // Where the stand-in keeps its records, and Ruddy looks for them: never the user's own.
        .env("CLAUDE_CONFIG_DIR", dir.join("claude-home"))
        .env_remove("RUDDY_MODEL")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

#[test]
#[ignore = "is run by the tests below, with a stand-in for Claude Code first on PATH"]
fn case() {
    let Ok(case) = std::env::var(CASE) else { return };
    let (app, root) = app_with_a_project();
    match case.as_str() {
        "gives-up" => gives_up(&app),
        "taken-over" => taken_over(&app, &root),
        "goes" => goes(&app),
        "waits" => waits_on_a_command(&app),
        "quiet" => says_nothing_after(&app),
        "stopped" => stopped_on_its_card(&app),
        "queued" => queued_for_the_turns_end(&app),
        "ended" => ends_what_it_left(&app),
        "compacts" => compacts_while_it_waits(&app),
        "leaves" => leaves_its_step_for_a_message(&app),
        "ends-itself" => a_step_that_ends_is_left_alone(&app),
        "team" => stays_on_its_step_for_the_team(&app),
        "compact-now" => compacts_now(&app),
        "compacting" => waits_out_its_compacting(&app),
        "fork-told" => a_fork_is_told_it_is_one(&app, &root),
        "stop-asks" => stop_asks_and_resume_goes_on(&app, &root),
        "stop-twice" => stop_pressed_twice(&app),
        "stop-deaf" => stop_not_heard(&app),
        "stop-early" => stopped_before_a_word(&app, &root),
        "stop-then-say" => told_while_it_stops(&app, &root),
        "session-lost" => a_session_that_is_gone(&app, &root),
        other => panic!("no case {other}"),
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_message_sent_while_it_compacts_waits_for_the_compacting() {
    with_stand_in("compacting", &format!("{BEGIN}{COMPACTS_WHILE_A_MESSAGE_COMES}"));
}

fn waits_out_its_compacting<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Hello.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    settled(app, &first.thread_id);
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(app, "p", "/compact", resume(), RunOptions::default(), Vec::new()).unwrap();
    let during = wait_for(app, &first.thread_id, |thread| thread.compacting.is_some());
    assert_eq!(during.status, Status::Working, "{during:#?}");
    // Sent with ↩ while it compacts: it waits for the compacting, which is not given up for it.
    dispatch(app, "p", "Reply forty-two.", resume(), RunOptions::default(), Vec::new()).unwrap();
    let thread = settled(app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("forty-two"), "{thread:#?}");
    assert!(!said("Compaction canceled.")(&thread), "the compacting was given up: {thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == runner::CUT_SHORT)), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text.starts_with("Conversation compacted"))), "{thread:#?}");
    assert!(thread.compacting.is_none(), "{thread:#?}");
}

fn wait_for<R: Runtime>(app: &AppHandle<R>, thread_id: &str, what: impl Fn(&Thread) -> bool) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let thread = current(app, thread_id);
        if what(&thread) {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out: {thread:#?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn said(words: &str) -> impl Fn(&Thread) -> bool + '_ {
    move |thread: &Thread| thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains(words)))
}

fn gone(pid: u32) -> bool {
    let out = crate::sys::command("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().is_empty()
}

fn gives_up<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Write a long list.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, said("long list"));
    // Sent while it writes: Claude Code is asked to take it at once.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(app, "p", "Stop. Reply forty-two.", resume, RunOptions::default(), Vec::new()).unwrap();
    // Between giving the turn up and taking the message, the thread is still at work: nothing
    // invites a second run on it.
    std::thread::sleep(Duration::from_millis(500));
    let between = current(app, &first.thread_id);
    assert_eq!(between.status, Status::Working, "{between:#?}");

    let thread = settled(app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("forty-two"), "the message was answered: {thread:#?}");
    assert!(
        !thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text.contains("reported an error"))),
        "giving way is no error: {thread:#?}"
    );
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == runner::CUT_SHORT)), "{thread:#?}");
}

fn taken_over<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    let first = dispatch(app, "p", "Work on it.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, said("Working on it"));
    let old = runner::run_pid(app, &first.thread_id).expect("the first run");

    // Another run of the thread starts while the first process is still at work.
    let cwd = root.join("project").real_path().unwrap().to_string_lossy().into_owned();
    runner::start(
        app,
        StartArgs {
            thread_id: first.thread_id.clone(),
            cwd,
            messages: vec![Message { id: new_id(), text: "Again.".into(), attachments: Vec::new() }],
            resume: Some("stand-in".into()),
            fork: false,
            fork_at: None,
            options: RunOptions::default(),
        },
    )
    .unwrap();
    let new = runner::run_pid(app, &first.thread_id).expect("the second run");
    assert_ne!(new, old);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !gone(old) {
        assert!(Instant::now() < deadline, "the first process ({old}) is still there");
        std::thread::sleep(Duration::from_millis(50));
    }
    // The first process's end is not taken for the second's.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(runner::run_pid(app, &first.thread_id), Some(new), "the second run still carries the thread");
    assert!(!gone(new), "the second process was left alone");
    assert_eq!(current(app, &first.thread_id).status, Status::Working);

    runner::stop(app, &first.thread_id);
    let thread = settled(app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(gone(new));
}

fn goes<R: Runtime>(app: &AppHandle<R>) {
    // Longer than a pipe holds: writing it waits for Claude Code to read, and it never does.
    let long = "Read this. ".repeat(30_000);
    let first = dispatch(app, "p", &long, Choice::New, RunOptions::default(), Vec::new()).unwrap();
    let thread = settled(app, &first.thread_id);
    assert_eq!(thread.status, Status::Failed, "{thread:#?}");
    let notice = thread.items.iter().rev().find_map(|item| match item {
        Item::Notice { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(
        notice.as_deref(),
        Some("Claude Code stopped before it read the prompt: No message found with message.uuid of: e66b5f89"),
        "{thread:#?}"
    );
}

/// What Claude Code was given, message by message, as the stand-in wrote it down.
fn told_in(folder: &std::path::Path) -> Vec<String> {
    let said = std::fs::read_to_string(folder.join("told.jsonl")).unwrap_or_default();
    said.lines()
        .map(|line| {
            let event: serde_json::Value = serde_json::from_str(line).unwrap();
            let content = &event["message"]["content"];
            content.as_str().map(str::to_string).unwrap_or_else(|| content.to_string())
        })
        .collect()
}

/// A fork Ruddy leads is told with its first message whose the agents and open work above it
/// are, and not with the next. A fork in normal mode is given the user's words alone.
fn a_fork_is_told_it_is_one<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    use tauri::Manager;
    let folder = root.join("project").real_path().unwrap();
    let thread = |id: &str, led: bool| -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": id, "projectId": "p", "title": id, "agent": "claude", "sessionId": format!("s-{id}"), "parentId": null,
            "createdAt": 1, "lastActiveAt": 1, "status": "idle", "leaf": "u2",
            "team": if led { serde_json::json!({ "pass": "abc" }) } else { serde_json::Value::Null },
            "items": [
                { "kind": "user", "id": format!("{id}-1"), "at": 1, "text": "Paint the keys" },
                { "kind": "asked", "id": format!("{id}-k"), "at": 2, "thread": "w-tanks", "name": "tanks-pla", "agent": "codex" },
                { "kind": "user", "id": format!("{id}-2"), "at": 3, "text": "Make the tanks more visible", "after": "u1" },
                { "kind": "notice", "id": format!("{id}-n"), "at": 4, "text": "Cut short to take your message." },
            ],
        }))
        .unwrap()
    };
    {
        let state = app.state::<crate::AppState>();
        let mut store = state.store.lock().unwrap();
        store.data.threads.push(thread("led", true));
        store.data.threads.push(thread("plain", false));
    }
    let led = RunOptions { ruddy: true, ..Default::default() };
    let sent = crate::fork(app.clone(), app.state::<crate::AppState>(), "led".into(), None, "Write the omni prompt".into(), Some(led.clone()), None).unwrap();
    let fork = settled(app, &sent.thread_id);
    assert!(fork.team.is_some() && fork.parent_id.as_deref() == Some("led") && fork.carried == 4, "{fork:#?}");
    let first = told_in(&folder).pop().expect("the fork's agent was given its first message");
    assert!(first.starts_with("[From Ruddy"), "{first}");
    let note = first.find("[This thread is a fork.").expect("the note");
    assert!(note > first.find("The swarm for this turn:").unwrap() && first.ends_with("asks, and ask agents only for that.\n\nWrite the omni prompt"), "{first}");
    assert!(first.contains("The agents asked there (tanks-pla) work for that thread"), "{first}");
    // What the window shows is the user's words, and the thread starts a turn of its own.
    assert!(matches!(&fork.items[fork.carried], Item::User { text, .. } if text == "Write the omni prompt"), "{fork:#?}");

    // The next message in the fork is told the team again, and nothing of the fork.
    dispatch(app, "p", "And one for the second cut", Choice::Resume { thread_id: fork.id.clone() }, led, Vec::new()).unwrap();
    settled(app, &fork.id);
    let next = told_in(&folder).pop().unwrap();
    assert!(next.starts_with("[From Ruddy") && !next.contains("This thread is a fork") && next.ends_with("And one for the second cut"), "{next}");

    // A fork in normal mode: the user's words, and nothing else.
    let plain = crate::fork(app.clone(), app.state::<crate::AppState>(), "plain".into(), None, "Write the omni prompt".into(), Some(RunOptions::default()), None).unwrap();
    let plain = settled(app, &plain.thread_id);
    assert!(plain.team.is_none(), "{plain:#?}");
    assert_eq!(told_in(&folder).pop().as_deref(), Some("Write the omni prompt"));
    assert_eq!(told_in(&folder).len(), 3);
}

#[test]
fn a_fork_ruddy_leads_is_told_its_conversation_is_another_threads_and_a_plain_one_nothing() {
    with_stand_in("fork-told", TELLS);
}

/// The turn is over and its result is in.
fn over(thread: &Thread) -> bool {
    thread.leaf.is_some()
}

/// What the thread's background cards say: what, the command, and how it stands.
fn background(thread: &Thread) -> Vec<(String, Option<String>, BackgroundState)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Background { what, command, state, .. } => Some((what.clone(), command.clone(), *state)),
            _ => None,
        })
        .collect()
}

/// The turn is over though what it left runs on: the thread is idle.
fn over_but_left_running(thread: &Thread) -> bool {
    over(thread) && thread.status == Status::Idle
}

fn running(pattern: &str) -> bool {
    crate::sys::command("/usr/bin/pgrep").args(["-f", pattern]).output().is_ok_and(|out| !out.stdout.is_empty())
}

fn waits_on_a_command<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    // The turn is over, and its command runs on: the thread is idle, with a card for the command
    // under the turn's reply.
    let thread = wait_for(app, &first.thread_id, over_but_left_running);
    let running = (String::from("Wait for the tests"), Some(String::from("sleep 30; echo tests done")), BackgroundState::Running);
    assert_eq!(background(&thread), vec![running], "{thread:#?}");
    assert!(matches!(thread.items.last(), Some(Item::Background { .. })), "{thread:#?}");
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    // The next message, with another model picked, goes to the process that waits on the command,
    // which is told of the model first. A new one would end the command.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    let sonnet = RunOptions { model: Some("sonnet".into()), ..RunOptions::default() };
    dispatch(app, "p", "What is 2+2?", resume, sonnet, Vec::new()).unwrap();
    let thread = wait_for(app, &first.thread_id, said("four"));
    assert!(said("four, on sonnet")(&thread), "{thread:#?}");
    assert!(!said("background command is done")(&thread), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "it was read: {thread:#?}");
    assert_eq!(runner::run_pid(app, &first.thread_id), Some(pid));
    assert_eq!(background(&thread).len(), 1, "one card for the command: {thread:#?}");

    // The command ends: its card says so, and the agent's turn of its own begins on a mark.
    let thread = wait_for(app, &first.thread_id, |thread| said("the background command is done")(thread) && thread.status == Status::Idle && gone(pid));
    assert_eq!(background(&thread)[0].2, BackgroundState::Done, "{thread:#?}");
    let woke = thread.items.iter().position(|item| matches!(item, Item::Woke { .. })).expect("a turn of its own");
    assert!(matches!(&thread.items[woke + 1], Item::Text { text, .. } if text.contains("background command is done")), "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Woke { .. })).count(), 1, "{thread:#?}");
    assert!(!said("never got the message")(&thread), "{thread:#?}");
}

fn says_nothing_after<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, over_but_left_running);
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    // Its input stays open while the command runs, and a while after it ends.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!gone(pid), "the run went while its command ran");
    let thread = wait_for(app, &first.thread_id, |_| gone(pid));
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(background(&thread)[0].2, BackgroundState::Done, "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Woke { .. })), "it began no turn: {thread:#?}");
}

fn stopped_on_its_card<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    let thread = wait_for(app, &first.thread_id, over_but_left_running);
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    let Some(Item::Background { task, .. }) = thread.items.last() else { panic!("a card: {thread:#?}") };
    crate::thread_do(app.clone(), first.thread_id.clone(), format!("background-stop:{task}"), None).unwrap();
    let thread = wait_for(app, &first.thread_id, |thread| background(thread)[0].2 == BackgroundState::Stopped);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    // Nothing runs any more, and nothing more is said: the process goes.
    let thread = wait_for(app, &first.thread_id, |_| gone(pid));
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Woke { .. })), "{thread:#?}");
}

fn queued_for_the_turns_end<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, said("starting it"));
    let to = Choice::Resume { thread_id: first.thread_id.clone() };
    let how = crate::How { queue: true, ..Default::default() };
    crate::dispatch_as(app, "p", "What is 2+2?", to, RunOptions::default(), Vec::new(), how).unwrap();
    // Queued for the end of the turn, which leaves a command running: taken then, by the process
    // that waits on the command, not when the command is over.
    let thread = wait_for(app, &first.thread_id, said("four"));
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "it was read: {thread:#?}");
    let asked = thread.items.iter().position(|item| matches!(item, Item::User { text, .. } if text == "What is 2+2?")).unwrap();
    assert!(matches!(thread.items[asked - 1], Item::Background { .. }), "after the first turn's card: {thread:#?}");
    let thread = wait_for(app, &first.thread_id, |thread| thread.status == Status::Idle && background(thread)[0].2 == BackgroundState::Done);
    assert_eq!(background(&thread).len(), 1, "{thread:#?}");
}

fn compacts_while_it_waits<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, over_but_left_running);
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(app, "p", "/compact", resume, RunOptions::default(), Vec::new()).unwrap();
    // Asked at the end of the turn that compacted, the process that waits on the command says how
    // full the context is now: the ring and the notice have it while that process stays.
    let thread = wait_for(app, &first.thread_id, |thread| thread.tokens.as_ref().is_some_and(|count| count.context == 9100));
    let note = thread.items.iter().find_map(|item| match item {
        Item::Notice { text, .. } if text.starts_with("Conversation compacted") => Some(text.as_str()),
        _ => None,
    });
    assert_eq!(note, Some("Conversation compacted: 9.1k tokens now, down from 52k."), "{thread:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(runner::run_pid(app, &first.thread_id), Some(pid), "counted while it stays");
    runner::stop(app, &first.thread_id);
    wait_for(app, &first.thread_id, |_| gone(pid));
}

fn ends_what_it_left<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Start it in the background.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, said("on it"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !running("sleep 3471") {
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Stop ends the agent, and the command it left, which leads a process group of its own.
    runner::stop(app, &first.thread_id);
    let thread = settled(app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while running("sleep 3471") {
        assert!(Instant::now() < deadline, "the command it left still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn on_a_step(thread: &Thread) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::Tool { state: ToolState::Running, .. }))
}

fn left_running(thread: &Thread) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == runner::LEFT_RUNNING))
}

const ASKED: &str = "What is 6 times 7?";

fn leaves_its_step_for_a_message<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Render the long clip.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, on_a_step);
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    // Sent now, while the command runs. Claude Code reads it only when the step is over, and the
    // command has ten minutes to go: after a moment the step is left running in the background.
    let sent = Instant::now();
    dispatch(app, "p", ASKED, Choice::Resume { thread_id: first.thread_id.clone() }, RunOptions::default(), Vec::new()).unwrap();
    let thread = wait_for(app, &first.thread_id, said("forty-two"));
    let waited = sent.elapsed();
    assert!(!said("never asked")(&thread), "{thread:#?}");
    assert!(waited >= Duration::from_secs(3) && waited < Duration::from_secs(9), "{waited:?}");
    // It was read, where a line says what was done for it; the step came back.
    let at = thread.items.iter().position(|item| matches!(item, Item::User { text, follow_up: None, .. } if text == ASKED)).expect("read");
    assert!(matches!(&thread.items[at - 1], Item::Notice { text, .. } if text == runner::LEFT_RUNNING), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Tool { id, state: ToolState::Ok, .. } if id == "toolu_long1")), "{thread:#?}");
    // The turn ends, and the command runs on: it has a card, with its own words and since its start.
    let thread = wait_for(app, &first.thread_id, over_but_left_running);
    let running = (String::from("Render the long clip"), Some(String::from("sleep 600; echo rendered")), BackgroundState::Running);
    assert_eq!(background(&thread), vec![running], "{thread:#?}");
    assert_eq!(runner::run_pid(app, &first.thread_id), Some(pid));
    // The command ends: its card says so, and the agent says it in a turn of its own.
    let thread = wait_for(app, &first.thread_id, |thread| said("the long command is done")(thread) && thread.status == Status::Idle && gone(pid));
    assert_eq!(background(&thread)[0].2, BackgroundState::Done, "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Woke { .. })).count(), 1, "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Notice { text, .. } if text == runner::LEFT_RUNNING)).count(), 1, "{thread:#?}");
}

fn a_step_that_ends_is_left_alone<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Render the long clip.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, on_a_step);
    dispatch(app, "p", ASKED, Choice::Resume { thread_id: first.thread_id.clone() }, RunOptions::default(), Vec::new()).unwrap();
    // Read a second later, when the step ended by itself. The step it went on to is its own.
    let thread = wait_for(app, &first.thread_id, |thread| over(thread) && thread.status == Status::Idle);
    assert!(said("forty-two")(&thread) && !said("asked to leave a step")(&thread), "{thread:#?}");
    assert!(!left_running(&thread) && background(&thread).is_empty(), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "it was read: {thread:#?}");
}

fn stays_on_its_step_for_the_team<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Render the long clip.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, on_a_step);
    // What the team tells a leading thread waits for the step, however long.
    let how = How { by: Some("team".into()), ..Default::default() };
    dispatch_as(app, "p", "[Report from art, on Codex: finished after 1m 0s, 3 steps.]\nDone.", Choice::Resume { thread_id: first.thread_id.clone() }, RunOptions::default(), Vec::new(), how).unwrap();
    let thread = wait_for(app, &first.thread_id, |thread| over(thread) && thread.status == Status::Idle);
    assert!(said("forty-two")(&thread) && !said("asked to leave a step")(&thread), "{thread:#?}");
    assert!(!left_running(&thread) && background(&thread).is_empty(), "{thread:#?}");
}

fn compacts_now<R: Runtime>(app: &AppHandle<R>) {
    let first = dispatch(app, "p", "Render the long clip.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, on_a_step);
    let pid = runner::run_pid(app, &first.thread_id).expect("the run");
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    // Typed while it works, the command is queued for the end of the turn: Claude Code reads one
    // only where a message begins.
    dispatch_as(app, "p", "/compact", resume(), RunOptions::default(), Vec::new(), How { queue: true, ..Default::default() }).unwrap();
    let held = current(app, &first.thread_id)
        .items
        .iter()
        .find_map(|item| match item {
            Item::User { id, text, follow_up: Some(FollowUp::Held), .. } if text == "/compact" => Some(id.clone()),
            _ => None,
        })
        .expect("queued");
    // Compact now, on its row: the turn ends for it, and the command the agent was on runs on.
    dispatch_as(app, "p", "/compact", resume(), RunOptions::default(), Vec::new(), How { cut: true, replaces: Some(held), ..Default::default() }).unwrap();
    let compacted = |thread: &Thread| thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text.contains("ompacted")));
    let counted = |thread: &Thread| thread.tokens.as_ref().is_some_and(|count| count.context == 8666);
    let thread = wait_for(app, &first.thread_id, |thread| compacted(thread) && counted(thread) && over_but_left_running(thread));
    assert!(!said("never asked")(&thread), "{thread:#?}");
    // The command was read once, where a line says what was done for it, and nothing waits.
    let at = thread.items.iter().position(|item| matches!(item, Item::User { text, follow_up: None, .. } if text == "/compact")).expect("read");
    assert!(matches!(&thread.items[at - 1], Item::Notice { text, .. } if text == runner::LEFT_RUNNING), "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::User { text, .. } if text == "/compact")).count(), 1, "{thread:#?}");
    assert!(thread.items[at..].iter().any(|item| matches!(item, Item::Notice { text, .. } if text.contains("ompacted"))), "{thread:#?}");
    // What it was on has a card, and the same process waits on it.
    let running = (String::from("Render the long clip"), Some(String::from("sleep 600; echo rendered")), BackgroundState::Running);
    assert_eq!(background(&thread), vec![running], "{thread:#?}");
    assert_eq!(runner::run_pid(app, &first.thread_id), Some(pid));
    // The command ends: the agent says so in a turn of its own, on the shortened conversation.
    let thread = wait_for(app, &first.thread_id, |thread| said("the long command is done")(thread) && thread.status == Status::Idle && gone(pid));
    assert_eq!(background(&thread)[0].2, BackgroundState::Done, "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Woke { .. })).count(), 1, "{thread:#?}");
}

#[test]
fn compact_now_ends_the_turn_and_leaves_its_command_running() {
    with_stand_in("compact-now", &format!("{BEGIN}{ON_A_LONG_STEP}{COMPACTS_NOW}"));
}

#[test]
fn a_message_sent_during_a_long_step_is_read_while_the_step_runs_on() {
    with_stand_in("leaves", &format!("{BEGIN}{ON_A_LONG_STEP}{LEAVES_ITS_STEP_WHEN_ASKED}"));
}

#[test]
fn a_step_that_ends_before_long_is_not_left_running() {
    with_stand_in("ends-itself", &format!("{BEGIN}{ON_A_LONG_STEP}{ENDS_ITS_STEP_ITSELF}"));
}

#[test]
fn a_report_from_the_team_leaves_no_step_running() {
    with_stand_in("team", &format!("{BEGIN}{ON_A_LONG_STEP}{STAYS_ON_ITS_STEP}"));
}

#[test]
fn a_message_sent_while_a_command_runs_in_the_background_is_taken_at_once() {
    with_stand_in("waits", &format!("{BEGIN}{LEFT_RUNNING}{WAITS_ON_A_COMMAND}"));
}

#[test]
fn a_run_whose_background_work_is_over_goes_though_it_says_nothing() {
    with_stand_in("quiet", &format!("{BEGIN}{LEFT_RUNNING}{SAYS_NOTHING_AFTER}"));
}

#[test]
fn a_command_left_in_the_background_is_stopped_from_its_card() {
    with_stand_in("stopped", &format!("{BEGIN}{LEFT_RUNNING}{STOPS_WHEN_ASKED}"));
}

#[test]
fn a_message_queued_for_a_turn_that_leaves_a_command_running_is_taken_when_it_ends() {
    with_stand_in("queued", &format!("{BEGIN}{LEFT_RUNNING}{ENDS_A_MOMENT_LATER}"));
}

#[test]
fn a_compacted_context_is_counted_while_the_process_waits_on_a_command() {
    with_stand_in("compacts", &format!("{BEGIN}{LEFT_RUNNING}{COMPACTS_WHILE_IT_WAITS}"));
}

#[test]
fn stop_ends_what_the_agent_left_running_too() {
    with_stand_in("ended", &format!("{BEGIN}{LEFT_RUNNING}{STARTS_A_REAL_ONE}"));
}

#[test]
fn a_turn_given_up_for_a_message_sent_now_is_no_failure() {
    with_stand_in("gives-up", &format!("{BEGIN}{GIVES_UP_WITH_AN_ERROR}"));
}

#[test]
fn a_second_run_of_a_thread_ends_the_first_and_keeps_the_thread() {
    with_stand_in("taken-over", &format!("{BEGIN}{KEEPS_AT_IT}"));
}

#[test]
fn claude_codes_own_words_say_why_it_went_before_the_prompt() {
    with_stand_in("goes", GOES_AT_ONCE);
}

fn is_running(thread: &Thread) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::Tool { state: ToolState::Running, .. }))
}

/// Has the stand-in on a command that sleeps for `seconds`, which no other test's does.
fn on_a_command<R: Runtime>(app: &AppHandle<R>, how: &str, seconds: u32) -> (String, String) {
    let first = dispatch(app, "p", &format!("Run it, {how}: sleep {seconds}"), Choice::New, RunOptions::default(), Vec::new()).unwrap();
    wait_for(app, &first.thread_id, is_running);
    let command = format!("sleep {seconds}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !running(&format!("^{command}")) {
        assert!(Instant::now() < deadline, "the command never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    (first.thread_id, command)
}

fn ends(command: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while running(&format!("^{command}")) {
        assert!(Instant::now() < deadline, "the command it was on still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn started_with(root: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(root.join("project").join("args.txt")).unwrap_or_default().lines().map(str::to_string).collect()
}

fn resume_it<R: Runtime>(app: &AppHandle<R>, id: &str) -> Thread {
    crate::thread_do(app.clone(), id.to_string(), "resume".into(), None).unwrap();
    assert_eq!(current(app, id).status, Status::Working);
    settled(app, id)
}

fn notices(thread: &Thread) -> Vec<&str> {
    thread.items.iter().filter_map(|item| match item { Item::Notice { text, .. } => Some(text.as_str()), _ => None }).collect()
}

fn stop_asks_and_resume_goes_on<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    let (id, command) = on_a_command(app, "please", 3481);
    let session = current(app, &id).session_id.expect("a session from the start");
    assert!(started_with(root)[0].contains(&format!("--session-id {session}")), "{:?}", started_with(root));
    let pressed = Instant::now();
    crate::stop(app.clone(), id.clone());
    // Until it has ended its turn the thread says that it is being stopped.
    assert!(current(app, &id).marks.stopping.is_some_and(|stopping| stopping.step.is_some() && !stopping.forced));
    let thread = settled(app, &id);
    assert!(pressed.elapsed() < Duration::from_secs(3), "it was asked, and not waited out: {:?}", pressed.elapsed());
    let halt = thread.halted().expect("a stop to go on from");
    assert_eq!((halt.during.as_deref(), halt.forced), (Some("Ran npm test"), false), "{thread:#?}");
    assert_eq!(notices(&thread), [crate::model::STOPPED], "and no error: {thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Tool { state: ToolState::Error, .. })), "{thread:#?}");
    assert_eq!((thread.session_id.as_deref(), thread.leaf.as_deref()), (Some(session.as_str()), None));
    ends(&command);

    // It goes on in the session it has, without a word of the user's.
    let thread = resume_it(app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str(), thread.halted()), (Status::Idle, "heard", None), "{thread:#?}");
    let started = started_with(root);
    assert!(started[1].contains(&format!("--resume {session}")) && !started[1].contains("--session-id"), "{started:?}");
    let told = told_in(&root.join("project"));
    assert!(told[1].contains("The step you were on did not finish: Ran npm test") && told[1].contains("Go on where you left off."), "{told:?}");
    assert_eq!(thread.items.iter().filter(|item| crate::model::is_resume(item)).count(), 1);
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { halt: Some(halt), .. } if halt.resumed)), "{thread:#?}");
}

fn stop_pressed_twice<R: Runtime>(app: &AppHandle<R>) {
    let (id, command) = on_a_command(app, "deaf", 3482);
    crate::stop(app.clone(), id.clone());
    std::thread::sleep(Duration::from_millis(600));
    let thread = current(app, &id);
    assert!(thread.status == Status::Working && thread.marks.stopping.is_some(), "it is given a moment: {thread:#?}");
    let pressed = Instant::now();
    crate::stop(app.clone(), id.clone());
    let thread = settled(app, &id);
    assert!(pressed.elapsed() < Duration::from_secs(2), "{:?}", pressed.elapsed());
    assert!(thread.halted().is_some_and(|halt| halt.forced), "{thread:#?}");
    // The command it was on goes too, though the process that led it had no time to see to it.
    ends(&command);
}

fn stop_not_heard<R: Runtime>(app: &AppHandle<R>) {
    let (id, command) = on_a_command(app, "deaf", 3483);
    let pressed = Instant::now();
    crate::stop(app.clone(), id.clone());
    let thread = settled(app, &id);
    let took = pressed.elapsed();
    assert!(took > Duration::from_secs(3) && took < Duration::from_secs(8), "{took:?}");
    assert!(thread.halted().is_some_and(|halt| !halt.forced), "{thread:#?}");
    ends(&command);
}

fn stopped_before_a_word<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    let first = dispatch(app, "p", "Be silent, then answer.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    let id = first.thread_id;
    // It has not said a word, and the thread has its session's id.
    let named = current(app, &id).session_id.expect("a session from the start");
    let deadline = Instant::now() + Duration::from_secs(5);
    while told_in(&root.join("project")).is_empty() {
        assert!(Instant::now() < deadline, "it never read the message");
        std::thread::sleep(Duration::from_millis(20));
    }
    crate::stop(app.clone(), id.clone());
    let thread = settled(app, &id);
    assert!(thread.halted().is_some(), "{thread:#?}");
    // It kept no record: there is no such session to carry on, and none is asked for.
    assert_eq!(thread.session_id, None);
    let thread = resume_it(app, &id);
    assert_eq!(last_reply(&thread), "heard", "{thread:#?}");
    let started = started_with(root);
    let now = thread.session_id.clone().expect("the new session");
    assert!(now != named && started[1].contains(&format!("--session-id {now}")) && !started[1].contains("--resume"), "{started:?}");
    // It may never have had the message, which goes again as it was.
    let told = told_in(&root.join("project"));
    assert!(told[1].contains("Be silent, then answer.") && !told[1].contains("Go on where"), "{told:?}");
}

fn told_while_it_stops<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    let (id, command) = on_a_command(app, "slow", 3484);
    let to = || Choice::Resume { thread_id: id.clone() };
    dispatch_as(app, "p", "Then do that.", to(), RunOptions::default(), Vec::new(), How { queue: true, ..Default::default() }).unwrap();
    crate::stop(app.clone(), id.clone());
    dispatch(app, "p", "Use the other one.", to(), RunOptions::default(), Vec::new()).unwrap();
    // What waited when Stop was pressed is put aside. What was said since is how to go on.
    let thread = wait_for(app, &id, |thread| thread.status == Status::Idle && said("heard")(thread));
    let of = |words: &str| thread.items.iter().find_map(|item| match item { Item::User { text, follow_up, .. } if text == words => Some(*follow_up), _ => None }).unwrap();
    assert_eq!((of("Then do that."), of("Use the other one.")), (Some(FollowUp::NotSent), None), "{thread:#?}");
    let told = told_in(&root.join("project"));
    assert!(told.len() == 2 && told[1].contains("Use the other one."), "{told:?}");
    assert!(started_with(root)[1].contains("--resume"), "{:?}", started_with(root));
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { halt: Some(halt), .. } if halt.resumed)), "{thread:#?}");
    ends(&command);
}

fn a_session_that_is_gone<R: Runtime>(app: &AppHandle<R>, root: &std::path::Path) {
    use tauri::Manager;
    let first = dispatch(app, "p", "Please answer.", Choice::New, RunOptions::default(), Vec::new()).unwrap();
    let id = first.thread_id;
    let before = settled(app, &id).session_id.expect("a session");
    // Its record is cleared, as Claude Code does after a while.
    std::fs::remove_file(crate::context::claude_record(&before).expect("its record")).unwrap();
    dispatch(app, "p", "And then?", Choice::Resume { thread_id: id.clone() }, RunOptions::default(), Vec::new()).unwrap();
    let thread = settled(app, &id);
    assert!(thread.status == Status::Failed && thread.marks.session_lost, "{thread:#?}");
    assert!(crate::thread_session_expired(app.state::<crate::AppState>(), id.clone()));
    // With a summary, it goes on with what it was asked last, in a session of its own.
    crate::thread_reset_session(app.clone(), id.clone(), true).unwrap();
    let thread = resume_it(app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str(), thread.marks.session_lost), (Status::Idle, "heard", false), "{thread:#?}");
    assert!(thread.session_id.as_ref().is_some_and(|now| *now != before));
    let told = told_in(&root.join("project"));
    let last = told.last().unwrap();
    assert!(last.contains("Please answer.") && last.contains("And then?"), "{told:?}");
}

#[test]
fn stop_asks_claude_code_to_end_its_turn_and_resume_goes_on_from_there() {
    with_stand_in("stop-asks", STOPPABLE);
}

#[test]
fn stop_pressed_again_ends_claude_code_and_the_command_it_is_on_at_once() {
    with_stand_in("stop-twice", STOPPABLE);
}

#[test]
fn a_stop_claude_code_does_not_hear_ends_it_after_a_moment() {
    with_stand_in("stop-deaf", STOPPABLE);
}

#[test]
fn a_thread_stopped_before_claude_code_said_a_word_sends_its_message_again() {
    with_stand_in("stop-early", STOPPABLE);
}

#[test]
fn a_message_sent_while_claude_code_stops_starts_its_next_turn() {
    with_stand_in("stop-then-say", STOPPABLE);
}

#[test]
fn a_session_claude_code_no_longer_has_goes_on_from_a_summary() {
    with_stand_in("session-lost", STOPPABLE);
}
