//! Hook mode: `nakama hook <HookName>` (PRD 04 FR-1 to FR-7).
//!
//! Reads the hook payload from stdin (capped in size and time) into its field allowlist
//! ([`payload`]), turns it into one schema event ([`mapping`]) and sends it to Nakama as one
//! framed batch. Every failure ends the run quietly: a missing or malformed payload sends nothing,
//! and an unreachable app is not retried.

mod lenient;
mod mapping;
mod payload;
mod summary;

use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::time::Duration;

use nakama_schema::{Batch, Timestamp};

use crate::timeout::run_with_timeout;
use crate::transport;

use self::mapping::Envelope;
use self::payload::HookPayload;

/// Largest hook payload the helper reads, in bytes. A larger payload is dropped unparsed.
///
/// Payloads can carry a tool's whole output (`PostToolUse`), which the helper never forwards, so
/// the cap is generous; it only protects the helper's memory.
const MAX_PAYLOAD_BYTES: u64 = 16 * 1024 * 1024;

/// Longest the helper waits for the payload on stdin. Claude Code writes it and closes stdin at
/// once; this covers a caller that never closes it.
const STDIN_TIMEOUT: Duration = Duration::from_millis(150);

/// Environment variable holding the session's inbox socket path (PRD 04 FR-6).
///
/// `CLAUDE_CODE_MESSAGING_TOKEN`, its companion, is never read.
const INBOX_SOCKET_ENV: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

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
    let Some(payload) = read_payload() else {
        return;
    };
    let envelope = Envelope {
        id: event_id(),
        timestamp: Timestamp::now(),
        // The guard `exec`s the helper, so its parent is the agent (FR-5).
        pid: std::os::unix::process::parent_id(),
        inbox_socket: inbox_socket(),
    };
    let Some(event) = mapping::to_event(hook_name, payload, envelope) else {
        return;
    };
    let Some(path) = transport::socket_path() else {
        return;
    };
    // Nakama may be closed, slow or stuck; the event is simply not delivered.
    let _ = transport::send_batch(path, &Batch::from(event));
}

/// Reads stdin into the payload allowlist, within [`STDIN_TIMEOUT`] and [`MAX_PAYLOAD_BYTES`].
///
/// `None` if stdin does not close in time, is too large, or is not a JSON object.
fn read_payload() -> Option<HookPayload> {
    let bytes = run_with_timeout(STDIN_TIMEOUT, || {
        let mut bytes = Vec::new();
        io::stdin()
            .lock()
            .take(MAX_PAYLOAD_BYTES + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    })?
    .ok()?;
    if bytes.len() as u64 > MAX_PAYLOAD_BYTES {
        return None;
    }
    parse_payload(&bytes)
}

/// Parses a payload: a JSON object, read into the allowlist. Anything else is `None`.
fn parse_payload(bytes: &[u8]) -> Option<HookPayload> {
    // A JSON array would otherwise be read as the struct's fields in order.
    let start = bytes.iter().find(|byte| !byte.is_ascii_whitespace())?;
    if *start != b'{' {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

/// The session's inbox socket path, if the agent set one.
fn inbox_socket() -> Option<String> {
    std::env::var_os(INBOX_SOCKET_ENV)?
        .into_string()
        .ok()
        .filter(|path| !path.is_empty())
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
        let payload = parse_payload(b" \n{\"session_id\": \"s\", \"extra\": [1, {\"a\": 2}]}")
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
                parse_payload(bytes).is_none(),
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }
}
