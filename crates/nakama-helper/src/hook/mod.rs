//! Hook mode: `nakama hook <HookName>` (PRD 04 FR-1 to FR-7, FR-12 to FR-15).
//!
//! Reads the hook payload from stdin (capped in time, not in size) into its field allowlist
//! ([`payload`]), works out from the environment which tool ran the hook and what of the
//! environment it may forward ([`guards`]), turns both into one schema event ([`mapping`]) and
//! sends it to Nakama as one framed batch. Every failure ends the run quietly: a missing or
//! malformed payload sends nothing, and an unreachable app is not retried beyond a full backlog
//! ([`transport`]).
//!
//! The time budgets depend on the hook ([`Budgets::for_hook`], spec question Q33): short for the
//! hooks Claude Code waits for, long for the ones it runs `async`.
//!
//! `PermissionRequest` is the one hook whose stdout Claude Code reads. A permission is held for
//! the app's decision until the user answers ([`permission`], RPL-1); anything else prints
//! [`permission::NO_DECISION`] at once.

mod attention;
mod desktop;
mod folders;
mod guards;
mod lenient;
mod mapping;
mod payload;
mod permission;
mod summary;
mod surrogates;
mod todos;

use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::time::Duration;

use nakama_schema::{Batch, Timestamp};

use crate::deadline::Budgets;
use crate::timeout::run_with_timeout;
use crate::transport;

use self::mapping::Envelope;
use self::payload::HookPayload;
use self::surrogates::replace_lone_surrogates;

/// Runs one hook: reads the payload, maps it and sends it. Never fails, and prints nothing except
/// for `PermissionRequest`: its decision, after a hold ([`permission`]), or
/// [`permission::NO_DECISION`].
pub fn run(hook_name: &str) {
    // The guard `exec`s the helper, so its parent is the agent (FR-5). Read first: an async hook
    // can wait seconds for stdin, and an agent that exits meanwhile leaves `launchd` as the parent.
    let parent = std::os::unix::process::parent_id();
    // When Claude Code ran the hook, not when its payload was read: an async hook's stdin can
    // take seconds, and the backend orders `PreToolUse` and `PermissionRequest` by these stamps.
    let timestamp = Timestamp::now();
    // `PermissionRequest` prints exactly one answer, on every path ([`Answer`]).
    let mut answer = Answer::for_hook(hook_name);
    let budgets = Budgets::for_hook(Some(hook_name));
    let Some((payload, bytes)) = read_payload(budgets.stdin) else {
        return;
    };
    let origin = guards::origin(
        non_empty_env,
        parent,
        payload.session_id.as_deref(),
        guards::Process::of,
    );
    let hold = answer
        .is_owed()
        .then(|| {
            permission::hold_for(
                &origin.tool,
                payload.tool_name.as_deref(),
                payload.tool_input.as_ref(),
            )
        })
        .flatten();
    // A held question's answer goes back in the call's own input (Q84): kept here, never sent.
    // Only as Claude Code sent it: an input it would not recognise is no answer (probe Q-9).
    // And only one the helper can answer as sent: the lenient copy `hold_for` read skips what it
    // cannot read, so it may see one question where the input has more.
    let input = (hold == Some(permission::Hold::Question))
        .then(|| bytes.as_deref().and_then(permission::raw_input))
        .flatten()
        .filter(permission::answerable);
    drop(bytes);
    let hold = hold.filter(|hold| *hold == permission::Hold::Permission || input.is_some());
    if hold.is_none() {
        // Not held: no decision, at once, before the event is sent.
        answer.print(None);
    }
    let envelope = Envelope {
        id: event_id(),
        timestamp,
        origin,
        entrypoint: non_empty_env(desktop::ENTRYPOINT_ENV),
    };
    let Some(event) = mapping::to_event(hook_name, payload, envelope) else {
        return;
    };
    let Some(path) = transport::socket_path() else {
        return;
    };
    match hold {
        // Nakama may be closed, slow or stuck; the event is simply not delivered.
        None => {
            let _ = transport::send_batch(path, &Batch::from(event), &budgets);
        }
        Some(hold) => {
            let output = permission::hold(path, event, &budgets, permission::hold_time())
                .and_then(|decision| permission::output(hold, decision, input));
            answer.print(output.as_deref());
        }
    }
}

/// What a `PermissionRequest` run prints: one answer, at most once. Dropped without one, it prints
/// [`permission::NO_DECISION`], so every path that returns early gives Claude Code its neutral
/// answer. Other hooks print nothing.
struct Answer {
    pending: bool,
}

impl Answer {
    /// Owed by `PermissionRequest` only, whose stdout Claude Code reads (PRD 04 FR-4).
    fn for_hook(hook_name: &str) -> Self {
        Self {
            pending: hook_name == permission::HOOK,
        }
    }

    /// Whether the run still owes Claude Code an answer.
    const fn is_owed(&self) -> bool {
        self.pending
    }

    /// Prints `decision`, or [`permission::NO_DECISION`] for `None`, unless already printed.
    fn print(&mut self, decision: Option<&[u8]>) {
        if !std::mem::take(&mut self.pending) {
            return;
        }
        let mut stdout = io::stdout().lock();
        // A closed stdout is Claude Code's concern; the helper still exits 0.
        let _ = stdout
            .write_all(decision.unwrap_or(permission::NO_DECISION))
            .and_then(|()| stdout.flush());
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.print(None);
    }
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
/// `None` if stdin does not close in time or is not a JSON object. The bytes come back too, for a
/// held question's input ([`permission::raw_input`]), but only exactly as Claude Code sent them:
/// none once a lone surrogate was replaced.
fn read_payload(budget: Duration) -> Option<(HookPayload, Option<Vec<u8>>)> {
    let mut bytes = run_with_timeout(budget, || {
        let mut bytes = Vec::new();
        io::stdin().lock().read_to_end(&mut bytes).map(|_| bytes)
    })?
    .ok()?;
    #[cfg(debug_assertions)]
    crate::probe::record_stdin(&bytes);
    let replaced = replace_lone_surrogates(&mut bytes);
    let payload = parse_object(&bytes)?;
    Some((payload, (!replaced).then_some(bytes)))
}

/// Parses a payload: a JSON object, read into the allowlist. Anything else is `None`. Lone
/// surrogate escapes are replaced first, so one cut emoji never fails the payload.
#[cfg(test)]
fn parse_payload(json: &mut [u8]) -> Option<HookPayload> {
    replace_lone_surrogates(json);
    parse_object(json)
}

/// Parses a payload whose lone surrogates were replaced ([`parse_payload`]).
fn parse_object(json: &[u8]) -> Option<HookPayload> {
    let mut deserializer = serde_json::Deserializer::from_slice(json);
    // Any other JSON value reads as `None`, so an array is never read as the fields in order.
    let payload: HookPayload = lenient::object(&mut deserializer).ok()??;
    deserializer.end().ok()?;
    Some(payload.with_camel_case())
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
