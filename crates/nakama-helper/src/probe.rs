//! Probe capture, in debug builds only: one JSON file per hook run, for the M2 probes HKH-P1
//! (permission events, #21), HKH-P2 (`agent_needs_input` versus Desktop's `wrap_up`, #22) and
//! ING-P1 (session end and liveness in Desktop, #15).
//!
//! `main.rs` declares this module under `#[cfg(debug_assertions)]`, and every call into it is under
//! the same attribute, so a release build contains none of it and never captures anything.
//!
//! **Off unless asked for.** A run captures only when the folder [`DIR_NAME`] exists in `$TMPDIR`
//! (`$TMPDIR/nakama-probe/`), is a real directory (not a symlink) and has no group or other
//! permission bits. `$TMPDIR` must be set: without it nothing is captured, so a test or a caller
//! with a cleared environment never writes to a shared `/tmp`. `docs/probes/scripts/probe-capture.sh`
//! creates and removes the folder.
//!
//! **What a file holds.** The hook name; the raw stdin payload as given (whole, however large);
//! start, stdin-read and finish times; the helper's PID and PPID, and the PID, parent PID, start
//! time and executable path of the parent and the next two ancestors (from `/bin/ps`, never their
//! arguments); the names of the environment variables that start with `CLAUDE`, and the values of
//! [`ENV_VALUE_ALLOWLIST`] only. No other value is ever read, so tokens such as
//! `CLAUDE_CODE_OAUTH_TOKEN` and `CLAUDE_CODE_MESSAGING_TOKEN` appear by name only.
//!
//! **It cannot change the run.** The payload is copied before it is parsed; everything else
//! happens after the hook has delivered its event (or given up), so what is sent, and when, is
//! unchanged. The file is written only while the run is well inside its hard deadline, on a
//! thread bounded by the time left, so a slow disk costs the file, not the session. Every failure
//! is ignored and nothing is printed, so the exit code and stdout are unchanged. The code below
//! never unwraps or indexes: the helper's panic hook exits the process, which would skip the file
//! and nothing else, since delivery is already done.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::timeout::run_with_timeout;

/// The capture folder's name inside `$TMPDIR`.
pub const DIR_NAME: &str = "nakama-probe";

/// The environment variables whose names are recorded: every one that starts with this.
const ENV_NAME_PREFIX: &str = "CLAUDE";

/// The only environment variables whose values are recorded. Every other variable, including
/// every token, is recorded by name only, or not at all.
pub const ENV_VALUE_ALLOWLIST: [&str; 5] = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_CODE_SESSION_NAME",
    "CLAUDE_JOB_DIR",
];

/// The capture file's format, bumped if a field changes meaning.
const FORMAT: u32 = 1;

/// Time kept back before the hard deadline: the file is skipped unless at least
/// [`MIN_WRITE_TIME`] is left after it, so the watchdog never races the write.
const MARGIN: Duration = Duration::from_millis(50);

/// The least time worth starting a capture with: the ancestry lookup and the write.
const MIN_WRITE_TIME: Duration = Duration::from_millis(50);

/// Most ancestors looked up, starting with the helper's parent.
const MAX_ANCESTORS: usize = 4;

/// The permission bits for group and other users: the capture folder must have none.
const GROUP_OR_OTHER: u32 = 0o077;

/// Mode of a capture file: owner read and write only.
const FILE_MODE: u32 = 0o600;

/// A capture in progress: set by [`start`] when the folder exists.
#[derive(Debug)]
struct Capture {
    dir: PathBuf,
    hook_name: String,
    started: Instant,
    started_at: SystemTime,
    stdin: Mutex<Option<(Vec<u8>, SystemTime)>>,
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();

/// Starts a capture for `hook_name` if the capture folder exists; otherwise does nothing.
pub fn start(hook_name: &str) {
    if let Some(dir) = capture_dir(std::env::var_os("TMPDIR").as_deref()) {
        let _ = CAPTURE.set(Capture {
            dir,
            hook_name: hook_name.to_owned(),
            started: Instant::now(),
            started_at: SystemTime::now(),
            stdin: Mutex::new(None),
        });
    }
}

/// Keeps a copy of the raw stdin payload, as read, for the capture in progress.
pub fn record_stdin(bytes: &[u8]) {
    if let Some(capture) = CAPTURE.get()
        && let Ok(mut stdin) = capture.stdin.lock()
    {
        *stdin = Some((bytes.to_vec(), SystemTime::now()));
    }
}

/// Writes the capture in progress, if any, unless less than [`MIN_WRITE_TIME`] is left before
/// `deadline` (measured from [`start`]) less [`MARGIN`].
pub fn finish(deadline: Duration) {
    let Some(capture) = CAPTURE.get() else {
        return;
    };
    let finished_at = SystemTime::now();
    let Some(left) = deadline
        .checked_sub(capture.started.elapsed())
        .and_then(|left| left.checked_sub(MARGIN))
        .filter(|left| *left >= MIN_WRITE_TIME)
    else {
        return;
    };
    let stdin = capture.stdin.lock().ok().and_then(|mut stdin| stdin.take());
    let dir = capture.dir.clone();
    let hook_name = capture.hook_name.clone();
    let started_at = capture.started_at;
    // The ancestry lookup gets half the time left; the write gets the rest.
    let ancestry_by = Instant::now() + left / 2;
    // The thread is abandoned if it runs late; the process exits right after, leaving at most a
    // hidden temporary file, never a partial capture under its final name.
    let _ = run_with_timeout(left, move || {
        let record = record(&hook_name, started_at, stdin, finished_at, ancestry_by);
        write_capture(&dir, &hook_name, started_at, &record)
    });
}

/// The capture folder in `tmpdir`, if it exists, is a real directory and is private.
fn capture_dir(tmpdir: Option<&OsStr>) -> Option<PathBuf> {
    let tmpdir = tmpdir.filter(|dir| !dir.is_empty())?;
    let dir = Path::new(tmpdir).join(DIR_NAME);
    let metadata = fs::symlink_metadata(&dir).ok()?;
    (metadata.is_dir() && metadata.permissions().mode() & GROUP_OR_OTHER == 0).then_some(dir)
}

/// The capture record (see the module docs for its fields).
fn record(
    hook_name: &str,
    started_at: SystemTime,
    stdin: Option<(Vec<u8>, SystemTime)>,
    finished_at: SystemTime,
    ancestry_by: Instant,
) -> Value {
    let (stdin_text, stdin_bytes, stdin_utf8, stdin_read_at) = match stdin {
        Some((bytes, read_at)) => {
            let len = bytes.len();
            match String::from_utf8(bytes) {
                Ok(text) => (Some(text), Some(len), Some(true), Some(read_at)),
                Err(error) => (
                    Some(String::from_utf8_lossy(error.as_bytes()).into_owned()),
                    Some(len),
                    Some(false),
                    Some(read_at),
                ),
            }
        }
        None => (None, None, None, None),
    };
    let (env_names, env_values) = claude_env(std::env::vars_os());
    json!({
        "format": FORMAT,
        "hook": hook_name,
        "started_at_us": micros(started_at),
        "stdin_read_at_us": stdin_read_at.map(micros),
        "finished_at_us": micros(finished_at),
        "pid": std::process::id(),
        "ppid": std::os::unix::process::parent_id(),
        "ancestors": ancestors(std::os::unix::process::parent_id(), ancestry_by),
        "env_names": env_names,
        "env_values": env_values,
        "stdin_bytes": stdin_bytes,
        "stdin_utf8": stdin_utf8,
        "stdin": stdin_text,
    })
}

/// The names of the variables in `vars` that start with [`ENV_NAME_PREFIX`], sorted, and the
/// values of those in [`ENV_VALUE_ALLOWLIST`]. Values outside the allowlist are never read.
fn claude_env(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> (Vec<String>, Map<String, Value>) {
    let mut names = Vec::new();
    let mut values = Map::new();
    for (name, value) in vars {
        let name = name.to_string_lossy().into_owned();
        if !name.starts_with(ENV_NAME_PREFIX) {
            continue;
        }
        if ENV_VALUE_ALLOWLIST.contains(&name.as_str()) {
            values.insert(
                name.clone(),
                Value::String(value.to_string_lossy().into_owned()),
            );
        }
        names.push(name);
    }
    names.sort();
    (names, values)
}

/// The helper's parent and up to [`MAX_ANCESTORS`] - 1 of its ancestors, nearest first, each
/// with its PID, parent PID, start time and executable path. Stops at launchd, at a process that
/// is gone, or at `by`.
fn ancestors(parent: u32, by: Instant) -> Vec<Value> {
    let mut found = Vec::new();
    let mut pid = parent;
    while found.len() < MAX_ANCESTORS && pid > 1 {
        let Some(left) = by.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(process) = run_with_timeout(left, move || ps(pid)).flatten() else {
            break;
        };
        pid = process.ppid;
        found.push(json!({
            "pid": process.pid,
            "ppid": process.ppid,
            "started": process.started,
            "exe": process.exe,
        }));
    }
    found
}

/// One process as `ps` reports it.
#[derive(Debug, PartialEq, Eq)]
struct Process {
    pid: u32,
    ppid: u32,
    started: String,
    exe: String,
}

/// Looks `pid` up with `/bin/ps`: its parent, start time and executable path (`comm`, which on
/// macOS is the full path), never its arguments.
fn ps(pid: u32) -> Option<Process> {
    let output = Command::new("/bin/ps")
        .args(["-o", "pid=,ppid=,lstart=,comm=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    parse_ps(&String::from_utf8_lossy(&output.stdout))
}

/// Parses one line of `ps -o pid=,ppid=,lstart=,comm=`: two numbers, a five-word start time
/// (`Mon Nov 30 11:21:02 2026`) and the executable path, which may contain spaces.
fn parse_ps(output: &str) -> Option<Process> {
    let mut rest = output.lines().next()?.trim_start();
    let mut words = Vec::with_capacity(7);
    for _ in 0..7 {
        let end = rest.find(char::is_whitespace)?;
        let (word, after) = rest.split_at(end);
        words.push(word);
        rest = after.trim_start();
    }
    let exe = rest.trim_end();
    let mut words = words.into_iter();
    let id = words.next()?.parse().ok()?;
    let parent = words.next()?.parse().ok()?;
    let started = words.collect::<Vec<_>>().join(" ");
    (!exe.is_empty()).then(|| Process {
        pid: id,
        ppid: parent,
        started,
        exe: exe.to_owned(),
    })
}

/// Writes `record` to `<start µs>-<pid>-<hook>.json` in `dir`, mode [`FILE_MODE`], through a
/// hidden temporary file renamed into place.
fn write_capture(
    dir: &Path,
    hook_name: &str,
    started_at: SystemTime,
    record: &Value,
) -> std::io::Result<()> {
    let hook: String = hook_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let name = format!("{}-{}-{hook}.json", micros(started_at), std::process::id());
    let temporary = dir.join(format!(".{name}.tmp"));
    let bytes = serde_json::to_vec(record)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    file.write_all(b"\n")?;
    drop(file);
    fs::rename(&temporary, dir.join(name))
}

/// Microseconds since the Unix epoch.
fn micros(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_micros()).unwrap_or(u64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn parses_ps_lines() {
        let process = parse_ps(
            "  14297 14296 Mon Nov  3 11:21:02 2026     /Applications/Some App.app/Contents/MacOS/claude\n",
        )
        .expect("a process");
        assert_eq!(
            process,
            Process {
                pid: 14297,
                ppid: 14296,
                started: "Mon Nov 3 11:21:02 2026".to_owned(),
                exe: "/Applications/Some App.app/Contents/MacOS/claude".to_owned(),
            }
        );
        for output in [
            "",
            "\n",
            "12 1 Mon Nov 3 11:21:02 2026",
            "x 1 a b c d e /bin/sh",
        ] {
            assert_eq!(parse_ps(output), None, "{output:?}");
        }
    }

    #[test]
    fn records_names_and_allowlisted_values_only() {
        let vars = [
            ("CLAUDE_CODE_OAUTH_TOKEN", "secret-oauth"),
            ("CLAUDE_CODE_MESSAGING_TOKEN", "secret-messaging"),
            ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_JOB_DIR", "/jobs/1"),
            ("ANTHROPIC_API_KEY", "secret-api"),
            ("HOME", "/home"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let (names, values) = claude_env(vars.into_iter());
        assert_eq!(
            names,
            [
                "CLAUDECODE",
                "CLAUDE_CODE_ENTRYPOINT",
                "CLAUDE_CODE_MESSAGING_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "CLAUDE_JOB_DIR",
            ]
        );
        assert_eq!(
            Value::Object(values),
            json!({"CLAUDE_CODE_ENTRYPOINT": "claude-desktop", "CLAUDE_JOB_DIR": "/jobs/1"})
        );
    }

    #[test]
    fn the_folder_must_exist_be_real_and_private() {
        let tmp = std::env::temp_dir().join(format!("nkp-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("tmp");
        let dir = tmp.join(DIR_NAME);
        assert_eq!(capture_dir(Some(tmp.as_os_str())), None, "absent");
        assert_eq!(capture_dir(None), None, "no TMPDIR");
        assert_eq!(capture_dir(Some(OsStr::new(""))), None, "empty TMPDIR");

        fs::create_dir(&dir).expect("dir");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("mode");
        assert_eq!(
            capture_dir(Some(tmp.as_os_str())),
            None,
            "readable by others"
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("mode");
        assert_eq!(capture_dir(Some(tmp.as_os_str())), Some(dir.clone()));

        fs::remove_dir(&dir).expect("remove");
        let target = tmp.join("elsewhere");
        fs::create_dir(&target).expect("target");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).expect("mode");
        std::os::unix::fs::symlink(&target, &dir).expect("symlink");
        assert_eq!(capture_dir(Some(tmp.as_os_str())), None, "symlink");
        fs::remove_dir_all(&tmp).expect("cleanup");
    }
}
