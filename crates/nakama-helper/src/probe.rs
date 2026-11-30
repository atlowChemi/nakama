//! Probe capture, in debug builds only: a record of each hook run, for the M2 probes HKH-P1
//! (permission events, #21), HKH-P2 (`agent_needs_input` versus Desktop's `wrap_up`, #22) and
//! ING-P1 (session end and liveness in Desktop, #15).
//!
//! `main.rs` declares this module under `#[cfg(debug_assertions)]`, and every call into it is under
//! the same attribute, so a release build contains none of it and never captures anything.
//!
//! **Off unless asked for.** A run captures only when the folder [`DIR_NAME`] exists in `$TMPDIR`
//! (`$TMPDIR/nakama-probe/`), is a real directory (not a symlink), has no group or other
//! permission bits, and is owned by the user the helper runs as. `$TMPDIR` must be set: without
//! it nothing is captured, so a test or a caller with a cleared environment never writes to a
//! shared `/tmp`. `docs/probes/scripts/probe-capture.sh` creates and removes the folder.
//!
//! **What is written.** Two files per run, both mode 0600, named `<start µs>-<pid>-<hook>`:
//!
//! - `.stdin`: the raw stdin payload, byte for byte, however large.
//! - `.json`: the record. The hook name; start, stdin-read and finish times; the payload's size
//!   and the name of its `.stdin` file; the helper's PID and PPID; the PID, parent PID, start time
//!   and executable of up to [`MAX_ANCESTORS`] processes above it (from `/bin/ps`, never their
//!   arguments; the executable is `ps`'s `comm`, which is a full path for an app but only `claude`
//!   for a CLI started by name); the names of the environment variables that start with `CLAUDE`,
//!   and the values of [`ENV_VALUE_ALLOWLIST`] only. No other value is ever read, so tokens, the
//!   account's email and UUIDs appear by name only. `complete` says whether the record is whole.
//!
//! **In two steps, so a cut-short run still leaves a trace.** As soon as stdin is read, a thread
//! writes a first record with `complete: false` (no process chain, no finish time), then the
//! `.stdin` file, while the hook carries on. After the hook is done, the full record replaces it if
//! time allows. A run killed, or out of time, after stdin was read leaves at least the first record
//! (its payload file may be missing if the run ended while writing it). A run whose stdin never
//! closed leaves a full record with no payload. A run killed before stdin was read leaves nothing,
//! so **a missing record is not proof that a hook did not fire**.
//!
//! **It cannot change the run.** The payload is copied before it is parsed and written on its own
//! thread, which the hook never waits for; the full record is written after the hook has delivered
//! its event (or given up), only while the run is well inside its hard deadline, on a thread
//! bounded by the time left. Every failure is ignored and nothing is printed, so what is sent, the
//! exit code and stdout are unchanged. The code below never unwraps or indexes: the helper's panic
//! hook exits the process.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::timeout::run_with_timeout;

/// The capture folder's name inside `$TMPDIR`.
pub const DIR_NAME: &str = "nakama-probe";

/// The environment variables whose names are recorded: every one that starts with this.
const ENV_NAME_PREFIX: &str = "CLAUDE";

/// The only environment variables whose values are recorded: none is a secret. Every other
/// variable, including every token, `CLAUDE_CODE_USER_EMAIL` and every `*_UUID`, is recorded by
/// name only, or not at all.
pub const ENV_VALUE_ALLOWLIST: [&str; 10] = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_PROJECT_DIR",
    "CLAUDE_CODE_SESSION_NAME",
    "CLAUDE_JOB_DIR",
    // The agent's executable, a path that includes the Claude Code version, for CLI sessions
    // too, where `ps` only says `claude`.
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_AGENT_SDK_VERSION",
    // The agent's PID, for liveness (ING-P1), and Claude Code's own session id.
    "CLAUDE_PID",
    "CLAUDE_CODE_SESSION_ID",
];

/// The record's format, bumped if a field changes meaning.
const FORMAT: u32 = 2;

/// Time kept back before the hard deadline: the full record is skipped unless at least
/// [`MIN_WRITE_TIME`] is left after it, so the watchdog never races the write.
const MARGIN: Duration = Duration::from_millis(50);

/// The least time worth starting the full record with: the ancestry lookup and the write.
const MIN_WRITE_TIME: Duration = Duration::from_millis(50);

/// Most processes looked up above the helper, starting with its parent.
const MAX_ANCESTORS: usize = 4;

/// The permission bits for group and other users: the capture folder must have none.
const GROUP_OR_OTHER: u32 = 0o077;

/// Mode of a capture file: owner read and write only.
const FILE_MODE: u32 = 0o600;

/// A capture in progress: set by [`start`] when the folder exists.
#[derive(Debug)]
struct Capture {
    folder: Folder,
    /// The files' name without extension: `<start µs>-<pid>-<hook>`.
    base: String,
    hook_name: String,
    started: Instant,
    started_at: SystemTime,
    /// Set by [`record_stdin`]: the payload's size and when it was read, and the first record's
    /// writer, which says when it is done.
    stdin: Mutex<Option<(usize, SystemTime, Receiver<()>)>>,
}

/// The capture folder, and the owner every file written to it must have.
#[derive(Debug, Clone)]
struct Folder {
    path: PathBuf,
    uid: u32,
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();

/// Starts a capture for `hook_name` if the capture folder exists; otherwise does nothing.
pub fn start(hook_name: &str) {
    if let Some(folder) = capture_folder(std::env::var_os("TMPDIR").as_deref()) {
        let started_at = SystemTime::now();
        let _ = CAPTURE.set(Capture {
            folder,
            base: base_name(hook_name, started_at),
            hook_name: hook_name.to_owned(),
            started: Instant::now(),
            started_at,
            stdin: Mutex::new(None),
        });
    }
}

/// Starts writing the first record and the raw stdin payload, on a thread the hook does not wait
/// for.
pub fn record_stdin(bytes: &[u8]) {
    let Some(capture) = CAPTURE.get() else {
        return;
    };
    let Ok(mut stdin) = capture.stdin.lock() else {
        return;
    };
    let read_at = SystemTime::now();
    let size = bytes.len();
    let payload = bytes.to_vec();
    let folder = capture.folder.clone();
    let base = capture.base.clone();
    let first = Record {
        hook_name: capture.hook_name.clone(),
        started_at: capture.started_at,
        stdin: Some((size, read_at)),
        finished_at: None,
        ancestors: None,
    };
    let (done, written) = mpsc::sync_channel(1);
    // If the thread cannot start, no first record; the full record is still tried.
    let started = thread::Builder::new().spawn(move || {
        write_first(&folder, &base, &first, &payload);
        let _ = done.send(());
    });
    if started.is_ok() {
        *stdin = Some((size, read_at, written));
    }
}

/// Writes the first record, then the payload. The record comes first, small and quick, so a run
/// cut short while a large payload is being written still leaves it; it stays if the payload
/// cannot be written.
fn write_first(folder: &Folder, base: &str, first: &Record, payload: &[u8]) {
    let _ = write_file(folder, &format!("{base}.json"), &first.to_bytes(base));
    let _ = write_file(folder, &format!("{base}.stdin"), payload);
}

/// Writes the full record of the capture in progress, if any, replacing the first one, unless less
/// than [`MIN_WRITE_TIME`] is left before `deadline` (measured from [`start`]) less [`MARGIN`].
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
    let by = Instant::now() + left;
    let stdin = capture.stdin.lock().ok().and_then(|mut stdin| stdin.take());
    let stdin = match stdin {
        // The first record must be on disk before the full one replaces it.
        Some((size, read_at, written)) => match written.recv_timeout(left / 2) {
            Ok(()) => Some((size, read_at)),
            Err(_) => return,
        },
        None => None,
    };
    let Some(left) = by.checked_duration_since(Instant::now()) else {
        return;
    };
    let folder = capture.folder.clone();
    let base = capture.base.clone();
    let hook_name = capture.hook_name.clone();
    let started_at = capture.started_at;
    // The ancestry lookup gets half the time left; the write gets the rest.
    let ancestry_by = Instant::now() + left / 2;
    // The thread is abandoned if it runs late; the process exits right after, leaving the first
    // record and at most a hidden temporary file, never a partial record under its final name.
    let _ = run_with_timeout(left, move || {
        let full = Record {
            hook_name,
            started_at,
            stdin,
            finished_at: Some(finished_at),
            ancestors: Some(ancestors(std::os::unix::process::parent_id(), ancestry_by)),
        };
        write_file(&folder, &format!("{base}.json"), &full.to_bytes(&base))
    });
}

/// The capture folder in `tmpdir`, if it exists, is a real directory, is private and has an owner.
fn capture_folder(tmpdir: Option<&OsStr>) -> Option<Folder> {
    let tmpdir = tmpdir.filter(|dir| !dir.is_empty())?;
    let path = Path::new(tmpdir).join(DIR_NAME);
    let metadata = fs::symlink_metadata(&path).ok()?;
    (metadata.is_dir() && metadata.permissions().mode() & GROUP_OR_OTHER == 0).then(|| Folder {
        path,
        uid: metadata.uid(),
    })
}

/// `<start µs>-<pid>-<hook>`, with the hook name cut to 64 safe characters.
fn base_name(hook_name: &str, started_at: SystemTime) -> String {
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
    format!("{}-{}-{hook}", micros(started_at), std::process::id())
}

/// A capture record: the first one has no finish time and no process chain.
#[derive(Debug)]
struct Record {
    hook_name: String,
    started_at: SystemTime,
    /// The payload's size and when it was read; `None` if stdin was never read.
    stdin: Option<(usize, SystemTime)>,
    finished_at: Option<SystemTime>,
    ancestors: Option<Vec<Value>>,
}

impl Record {
    /// The record as one JSON line (see the module docs for its fields).
    fn to_bytes(&self, base: &str) -> Vec<u8> {
        let (env_names, env_values) = claude_env(std::env::vars_os());
        let record = json!({
            "format": FORMAT,
            "complete": self.finished_at.is_some(),
            "hook": self.hook_name,
            "started_at_us": micros(self.started_at),
            "stdin_read_at_us": self.stdin.map(|(_, read_at)| micros(read_at)),
            "finished_at_us": self.finished_at.map(micros),
            "stdin_bytes": self.stdin.map(|(size, _)| size),
            "stdin_file": self.stdin.map(|_| format!("{base}.stdin")),
            "pid": std::process::id(),
            "ppid": std::os::unix::process::parent_id(),
            "ancestors": self.ancestors,
            "env_names": env_names,
            "env_values": env_values,
        });
        let mut bytes = serde_json::to_vec(&record).unwrap_or_default();
        bytes.push(b'\n');
        bytes
    }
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

/// The helper's parent and its ancestors, nearest first, at most [`MAX_ANCESTORS`], each with its
/// PID, parent PID, start time and executable. Stops at launchd, at a process that is gone, or at
/// `by`.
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

/// Looks `pid` up with `/bin/ps`: its parent, start time and `comm` (a full path for an app, the
/// command name for a program started by name), never its arguments. The C locale keeps the start
/// time in the five English words [`parse_ps`] reads, whatever locale the session has.
fn ps(pid: u32) -> Option<Process> {
    let output = Command::new("/bin/ps")
        .args(["-o", "pid=,ppid=,lstart=,comm=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    parse_ps(&String::from_utf8_lossy(&output.stdout))
}

/// Parses one line of `ps -o pid=,ppid=,lstart=,comm=` in the C locale: two numbers, a five-word
/// start time (`Mon Nov 30 11:21:02 2026`) and the executable, which may contain spaces.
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

/// Writes `bytes` to `name` in `folder`, mode [`FILE_MODE`], through a hidden temporary file
/// renamed into place, so the file is never seen half written. The temporary file is removed on
/// failure, and when it turns out not to be owned by the folder's owner (the helper runs as
/// another user), in which case nothing is written.
fn write_file(folder: &Folder, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = folder.path.join(format!(".{name}.tmp"));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(FILE_MODE)
            .open(&temporary)?;
        if file.metadata()?.uid() != folder.uid {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        file.write_all(bytes)?;
        drop(file);
        fs::rename(&temporary, folder.path.join(name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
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
            ("CLAUDE_CODE_USER_EMAIL", "secret-email"),
            ("CLAUDE_CODE_ACCOUNT_UUID", "secret-uuid"),
            ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop"),
            ("CLAUDE_CODE_EXECPATH", "/versions/2.1.322"),
            ("CLAUDE_PID", "42"),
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
                "CLAUDE_CODE_ACCOUNT_UUID",
                "CLAUDE_CODE_ENTRYPOINT",
                "CLAUDE_CODE_EXECPATH",
                "CLAUDE_CODE_MESSAGING_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "CLAUDE_CODE_USER_EMAIL",
                "CLAUDE_JOB_DIR",
                "CLAUDE_PID",
            ]
        );
        assert_eq!(
            Value::Object(values),
            json!({
                "CLAUDE_CODE_ENTRYPOINT": "claude-desktop",
                "CLAUDE_CODE_EXECPATH": "/versions/2.1.322",
                "CLAUDE_JOB_DIR": "/jobs/1",
                "CLAUDE_PID": "42",
            })
        );
    }

    #[test]
    fn no_allowlisted_variable_is_a_secret() {
        for name in ENV_VALUE_ALLOWLIST {
            for secret in ["TOKEN", "KEY", "SECRET", "EMAIL", "UUID", "PASSWORD"] {
                assert!(!name.contains(secret), "{name}");
            }
        }
    }

    #[test]
    fn the_folder_must_exist_be_real_and_private() {
        let tmp = std::env::temp_dir().join(format!("nkp-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("tmp");
        let dir = tmp.join(DIR_NAME);
        let found = |tmpdir: Option<&OsStr>| capture_folder(tmpdir).map(|folder| folder.path);
        assert_eq!(found(Some(tmp.as_os_str())), None, "absent");
        assert_eq!(found(None), None, "no TMPDIR");
        assert_eq!(found(Some(OsStr::new(""))), None, "empty TMPDIR");

        fs::create_dir(&dir).expect("dir");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("mode");
        assert_eq!(found(Some(tmp.as_os_str())), None, "readable by others");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("mode");
        assert_eq!(found(Some(tmp.as_os_str())), Some(dir.clone()));

        fs::remove_dir(&dir).expect("remove");
        let target = tmp.join("elsewhere");
        fs::create_dir(&target).expect("target");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).expect("mode");
        std::os::unix::fs::symlink(&target, &dir).expect("symlink");
        assert_eq!(found(Some(tmp.as_os_str())), None, "symlink");
        fs::remove_dir_all(&tmp).expect("cleanup");
    }

    #[test]
    fn the_first_record_is_kept_when_the_payload_cannot_be_written() {
        let tmp = std::env::temp_dir().join(format!("nkp-first-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("tmp");
        let folder = Folder {
            path: tmp.clone(),
            uid: fs::metadata(&tmp).expect("metadata").uid(),
        };
        // The payload's temporary file cannot be created: a directory holds its name.
        fs::create_dir(tmp.join(".1-2-Stop.stdin.tmp")).expect("blocker");
        let first = Record {
            hook_name: "Stop".to_owned(),
            started_at: SystemTime::now(),
            stdin: Some((3, SystemTime::now())),
            finished_at: None,
            ancestors: None,
        };
        write_first(&folder, "1-2-Stop", &first, b"{ }");
        let record: Value =
            serde_json::from_slice(&fs::read(tmp.join("1-2-Stop.json")).expect("the record"))
                .expect("JSON");
        assert_eq!(record["complete"], false);
        assert_eq!(record["stdin_bytes"], 3);
        assert!(!tmp.join("1-2-Stop.stdin").exists());
        fs::remove_dir_all(&tmp).expect("cleanup");
    }

    #[test]
    fn a_folder_owned_by_someone_else_gets_nothing() {
        let tmp = std::env::temp_dir().join(format!("nkp-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("tmp");
        let mine = fs::metadata(&tmp).expect("metadata").uid();
        let other = Folder {
            path: tmp.clone(),
            uid: mine.wrapping_add(1),
        };
        assert!(write_file(&other, "x.json", b"{}").is_err());
        let left: Vec<_> = fs::read_dir(&tmp).expect("read").collect();
        assert!(left.is_empty(), "the temporary file is removed: {left:?}");

        let own = Folder {
            path: tmp.clone(),
            uid: mine,
        };
        write_file(&own, "x.json", b"{}").expect("written");
        let mode = fs::metadata(tmp.join("x.json"))
            .expect("file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, FILE_MODE);
        fs::remove_dir_all(&tmp).expect("cleanup");
    }
}
