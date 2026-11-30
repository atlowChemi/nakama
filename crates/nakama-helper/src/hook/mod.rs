//! Hook mode: `nakama hook <HookName>` (PRD 04 FR-1 to FR-7).
//!
//! Reads the hook payload from stdin (capped in time, not in size) into its field allowlist
//! ([`payload`]), turns it into one schema event ([`mapping`]) and sends it to Nakama as one
//! framed batch. Every failure ends the run quietly: a missing or malformed payload sends nothing,
//! and an unreachable app is not retried beyond a full backlog ([`transport`]).
//!
//! The time budgets depend on the hook ([`Budgets::for_hook`], spec question Q33): short for the
//! hooks Claude Code waits for, long for the ones it runs `async`.

mod desktop;
mod lenient;
mod mapping;
mod payload;
mod summary;
mod surrogates;

use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::time::Duration;

use nakama_schema::{Batch, ReportingTool, Timestamp};

use crate::deadline::Budgets;
use crate::timeout::run_with_timeout;
use crate::transport;

use self::mapping::Envelope;
use self::payload::HookPayload;
use self::surrogates::replace_lone_surrogates;

/// Environment variable holding the session's inbox socket path (PRD 04 FR-6).
///
/// `CLAUDE_CODE_MESSAGING_TOKEN`, its companion, is never read.
const INBOX_SOCKET_ENV: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

/// The session's project folder: the directory Claude Code was started in (PRD 04 FR-5a).
///
/// Claude Code sets it for every hook command, and unlike the payload's `cwd` it does not follow
/// the shell when the session runs `cd`.
const PROJECT_DIR_ENV: &str = "CLAUDE_PROJECT_DIR";

/// Set in Claude Code background jobs and daemon workers (PRD 04 FR-13).
const BACKGROUND_JOB_ENV: &str = "CLAUDE_JOB_DIR";

/// The hook whose stdout is read as a permission decision (PRD 04 FR-4).
const PERMISSION_REQUEST: &str = "PermissionRequest";

/// What `PermissionRequest` prints: no decision. Permission hooks may fail closed on empty
/// stdout, so it is printed on every path, before anything that could fail.
const NO_DECISION: &[u8] = b"{}";

/// Runs one hook: reads the payload, maps it and sends it. Never fails, and prints nothing except
/// [`NO_DECISION`] for `PermissionRequest`.
pub fn run(hook_name: &str) {
    if hook_name == PERMISSION_REQUEST {
        let mut stdout = io::stdout().lock();
        // A closed stdout is Claude Code's concern; the helper still exits 0.
        let _ = stdout.write_all(NO_DECISION).and_then(|()| stdout.flush());
    }
    let budgets = Budgets::for_hook(Some(hook_name));
    let Some(payload) = read_payload(budgets.stdin) else {
        return;
    };
    let envelope = Envelope {
        id: event_id(),
        timestamp: Timestamp::now(),
        // The guard `exec`s the helper, so its parent is the agent (FR-5).
        pid: std::os::unix::process::parent_id(),
        project_dir: project_dir(),
        host_session_id: desktop::host_session_id(),
        host_title: desktop::host_title(),
        inbox_socket: inbox_socket(),
        tool: reporting_tool(),
    };
    let Some(event) = mapping::to_event(hook_name, payload, envelope) else {
        return;
    };
    let Some(path) = transport::socket_path() else {
        return;
    };
    // Nakama may be closed, slow or stuck; the event is simply not delivered.
    let _ = transport::send_batch(path, &Batch::from(event), &budgets);
}

/// Reads stdin into the payload allowlist. Stdin must close within `budget` ([`Budgets::stdin`]):
/// Claude Code writes the payload and closes it at once; the budget covers a large payload moving
/// through the pipe, and a caller that never closes it.
///
/// The payload's size is not capped: it can carry a tool's whole output or a written file's
/// content twice, which the helper never forwards. It is held once as bytes, and every field
/// outside the allowlist is skipped while parsing without being copied. The event it maps to is
/// small whatever the payload's size, so the wire's line cap (spec question Q30) still holds.
///
/// `None` if stdin does not close in time or is not a JSON object.
fn read_payload(budget: Duration) -> Option<HookPayload> {
    let mut bytes = run_with_timeout(budget, || {
        let mut bytes = Vec::new();
        io::stdin().lock().read_to_end(&mut bytes).map(|_| bytes)
    })?
    .ok()?;
    #[cfg(debug_assertions)]
    crate::probe::record_stdin(&bytes);
    parse_payload(&mut bytes)
}

/// Parses a payload: a JSON object, read into the allowlist. Anything else is `None`. Lone
/// surrogate escapes are replaced first, so one cut emoji never fails the payload.
fn parse_payload(json: &mut [u8]) -> Option<HookPayload> {
    replace_lone_surrogates(json);
    let mut deserializer = serde_json::Deserializer::from_slice(json);
    // Any other JSON value reads as `None`, so an array is never read as the fields in order.
    let payload = lenient::object(&mut deserializer).ok()??;
    deserializer.end().ok()?;
    Some(payload)
}

/// The tool that ran the hook (spec question Q28): a Claude Code background job when
/// [`BACKGROUND_JOB_ENV`] is set, otherwise Claude Code.
///
/// Other tools that import Claude Code's hooks are not told apart yet: HKH-5 adds them, and
/// until then they are labelled Claude Code.
fn reporting_tool() -> ReportingTool {
    if std::env::var_os(BACKGROUND_JOB_ENV).is_some_and(|dir| !dir.is_empty()) {
        ReportingTool::ClaudeCodeBackgroundJob
    } else {
        ReportingTool::ClaudeCode
    }
}

/// The session's inbox socket path, if the agent set one.
fn inbox_socket() -> Option<String> {
    non_empty_env(INBOX_SOCKET_ENV)
}

/// The session's project folder, if the agent set one.
fn project_dir() -> Option<String> {
    non_empty_env(PROJECT_DIR_ENV)
}

/// An environment variable's value, unless it is unset, empty or not valid UTF-8.
fn non_empty_env(name: &str) -> Option<String> {
    std::env::var_os(name)?
        .into_string()
        .ok()
        .filter(|value| !value.is_empty())
}

/// A random event id: 128 bits as 32 lowercase hex digits.
///
/// The standard library's `RandomState` is seeded from the operating system's random source, which
/// is enough to keep ids unique without a dependency.
fn event_id() -> String {
    let high = RandomState::new().hash_one(std::process::id());
    let low = RandomState::new().hash_one(Timestamp::now().as_micros());
    format!("{high:016x}{low:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_json_objects() {
        let payload =
            parse_payload(&mut b" \n{\"session_id\": \"s\", \"extra\": [1, {\"a\": 2}]}".to_vec())
                .expect("an object");
        assert_eq!(payload.session_id.as_deref(), Some("s"));
        for bytes in [
            &b""[..],
            b"  ",
            b"[\"s\", \"/work\"]",
            b"null",
            b"\"text\"",
            b"7",
            b"{\"session_id\":",
            b"{} trailing",
        ] {
            assert!(
                parse_payload(&mut bytes.to_vec()).is_none(),
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn lone_surrogates_do_not_fail_the_payload() {
        let payload = parse_payload(
            &mut br#"{"session_id": "s\ud83d", "last_assistant_message": "a\udc00", "x": "\ud800"}"#.to_vec(),
        )
        .expect("an object");
        assert_eq!(payload.session_id.as_deref(), Some("s\u{fffd}"));
        assert_eq!(payload.last_message_preview.as_deref(), Some("a\u{fffd}"));
    }
}
