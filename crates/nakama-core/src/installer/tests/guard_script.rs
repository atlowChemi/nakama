//! The guard script as Connect writes it, run the way Claude Code runs it: through `sh -c` for a
//! shell command line, directly for exec form (AC-5, Q9). A stub stands in for the helper; the
//! helper crate's tests run the real one through the guard.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use serde_json::Value;

use super::super::targets::claude_hooks::is_nakama_group;
use super::super::{Action, ClaudeCodeVersion};
use super::{Home, mode, run};

const PAYLOAD: &str = r#"{"session_id":"s","hook_event_name":"Stop"}"#;

/// The installed command for `event`: `(command, args)`.
fn command_for(home: &Home, event: &str) -> (String, Vec<String>) {
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let group = value["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| is_nakama_group(g))
        .unwrap()
        .clone();
    let handler = &group["hooks"][0];
    let args = handler["args"]
        .as_array()
        .map(|a| a.iter().map(|s| s.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default();
    (handler["command"].as_str().unwrap().to_owned(), args)
}

/// Held while a hook runs: on macOS, children spawned at once from several test threads can
/// inherit each other's pipes, so one test's output could wait on another's process.
static ONE_HOOK_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Runs a hook the way Claude Code does, with a clean environment whose `HOME` is the test home.
fn run_hook(home: &Home, command: &str, args: &[String]) -> Output {
    let _one = ONE_HOOK_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut cmd = if args.is_empty() {
        let mut sh = Command::new("/bin/sh");
        sh.arg("-c").arg(command);
        sh
    } else {
        let mut exec = Command::new(command);
        exec.args(args);
        exec
    };
    let mut child = cmd
        .env_clear()
        .env("HOME", home.paths.claude_config_dir.parent().unwrap())
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The guard may exit without reading its input; a closed pipe is fine.
    let _ = child.stdin.take().unwrap().write_all(PAYLOAD.as_bytes());
    child.wait_with_output().unwrap()
}

fn connected(version: ClaudeCodeVersion) -> Home {
    let home = Home::new();
    run(&home.claude_code_at(version), Action::Connect);
    assert_eq!(mode(&home.paths.guard()), 0o755);
    home
}

const SHELL_FORM: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 100);
const EXEC_FORM: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 322);

/// AC-5: with the app deleted, every hook command exits 0 and prints nothing, through `sh -c` and
/// in exec form; `PermissionRequest` prints the neutral `{}`.
#[test]
fn with_the_app_missing_a_hook_exits_0_silently() {
    for version in [SHELL_FORM, EXEC_FORM] {
        let home = connected(version);
        assert!(!home.paths.helper.exists());
        for event in ["SessionStart", "Stop", "PermissionRequest"] {
            let (command, args) = command_for(&home, event);
            assert_eq!(args.is_empty(), version == SHELL_FORM);
            let output = run_hook(&home, &command, &args);
            assert_eq!(output.status.code(), Some(0), "{event} {version:?}");
            assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{event}");
            let expected = if event == "PermissionRequest" {
                "{}"
            } else {
                ""
            };
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{event}");
        }
    }
}

/// A helper that is there but not executable counts as missing.
#[test]
fn a_helper_that_is_not_executable_counts_as_missing() {
    let home = connected(EXEC_FORM);
    fs::create_dir_all(home.paths.helper.parent().unwrap()).unwrap();
    fs::write(&home.paths.helper, "#!/bin/sh\necho ran\n").unwrap();
    let (command, args) = command_for(&home, "Stop");
    let output = run_hook(&home, &command, &args);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

/// A directory where the helper should be (`-x` is true for one) counts as missing too:
/// `PermissionRequest` still gets its `{}` and nothing reaches stderr.
#[test]
fn a_directory_in_place_of_the_helper_counts_as_missing() {
    let home = connected(EXEC_FORM);
    fs::create_dir_all(&home.paths.helper).unwrap();
    for (event, expected) in [("Stop", ""), ("PermissionRequest", "{}")] {
        let (command, args) = command_for(&home, event);
        let output = run_hook(&home, &command, &args);
        assert_eq!(output.status.code(), Some(0), "{event}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{event}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{event}");
    }
}

/// Q9 / PRD 04 FR-5: the guard `exec`s the helper with `hook <Event>`, so the process that ran the
/// hook command is the helper's parent, in both forms. The stub records its parent PID, its own
/// PID and its arguments.
#[test]
fn the_guard_execs_the_helper_as_a_direct_child_of_the_agent() {
    for version in [SHELL_FORM, EXEC_FORM] {
        let home = connected(version);
        let record = home.dir.path().join("record");
        fs::create_dir_all(home.paths.helper.parent().unwrap()).unwrap();
        fs::write(
            &home.paths.helper,
            format!(
                "#!/bin/sh\necho \"$PPID $* $(cat)\" > '{}'\n",
                record.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&home.paths.helper, fs::Permissions::from_mode(0o755)).unwrap();
        let (command, args) = command_for(&home, "Stop");
        let output = run_hook(&home, &command, &args);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        let recorded = fs::read_to_string(&record).unwrap();
        assert_eq!(
            recorded.trim_end(),
            format!("{} hook Stop {PAYLOAD}", std::process::id()),
            "{version:?}"
        );
    }
}

/// A helper path with a space and a quote is quoted in the script.
#[test]
fn an_unusual_helper_path_is_quoted() {
    let mut home = Home::new();
    home.paths.helper = home
        .dir
        .path()
        .join("Apps it's/Nakama.app/Contents/MacOS/nakama");
    run(&home.claude_code_at(EXEC_FORM), Action::Connect);
    fs::create_dir_all(home.paths.helper.parent().unwrap()).unwrap();
    fs::write(&home.paths.helper, "#!/bin/sh\nprintf '%s' \"$*\"\n").unwrap();
    fs::set_permissions(&home.paths.helper, fs::Permissions::from_mode(0o755)).unwrap();
    let (command, args) = command_for(&home, "Stop");
    let output = run_hook(&home, &command, &args);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hook Stop");
}
