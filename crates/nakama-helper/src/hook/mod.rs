//! Hook mode: `nakama hook <HookName>` (PRD 04 FR-1 to FR-6).
//!
//! Reads the hook payload from stdin (capped in size and time), turns it into one schema event
//! ([`mapping`]) and sends it to Nakama as one framed batch. Every failure ends the run quietly:
//! a missing or malformed payload sends nothing, and an unreachable app is not retried.

mod mapping;

use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read};
use std::time::Duration;

use nakama_schema::{Batch, Timestamp};
use serde_json::Value;

use crate::timeout::run_with_timeout;
use crate::transport;

use self::mapping::Envelope;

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

/// Runs one hook: reads the payload, maps it and sends it. Never prints, never fails.
pub fn run(hook_name: &str) {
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
    let Some(event) = mapping::to_event(hook_name, &payload, envelope) else {
        return;
    };
    let Some(path) = transport::socket_path() else {
        return;
    };
    // Nakama may be closed, slow or stuck; the event is simply not delivered.
    let _ = transport::send_batch(path, &Batch::from(event));
}

/// Reads stdin as a JSON object, within [`STDIN_TIMEOUT`] and [`MAX_PAYLOAD_BYTES`].
///
/// `None` if stdin does not close in time, is too large, or is not a JSON object.
fn read_payload() -> Option<Value> {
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
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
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
