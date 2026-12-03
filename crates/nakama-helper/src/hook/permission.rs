//! Holding `PermissionRequest` for the app's decision (RPL-1, PRD 09 FR-1 to FR-3).
//!
//! Claude Code shows its own permission prompt for as long as the hook runs, and ends the hook
//! with `SIGTERM` as soon as the user answers there (RPL-P1). So the helper can hold the request
//! until the user answers anywhere (spec question Q82):
//!
//! 1. It sends the attention event with a `permission_decision` request ([`hold`]) and keeps the
//!    connection open.
//! 2. The app answers allow or deny when the user decides in Nakama, and `undecided` when the
//!    request stops being on offer (it was answered in the session, or the session moved on).
//! 3. The helper prints Claude Code's decision output for allow and deny ([`decision_output`]),
//!    and [`NO_DECISION`] for anything else.
//!
//! The hold has no time limit of Nakama's own: it waits as long as Claude Code lets the hook run,
//! the `timeout` the installer writes on the entry
//! ([`nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`]), which the request carries as its
//! `timeout_ms`. When the user answers in the session, Claude Code's `SIGTERM` ends the process at
//! once, printing nothing; the app sees the connection close and drops the request.
//!
//! What is never held ([`hold_for`]): `AskUserQuestion`, which fires `PermissionRequest` too but
//! is a question (HKH-3), and requests from anything but Claude Code itself, which may not show a
//! prompt of their own while the hook runs. For those the helper prints [`NO_DECISION`] at once.
//! Allowing is always for this one call: the output never carries `updatedPermissions`, so no
//! permission rule is ever written (FR-3).

use std::path::PathBuf;
use std::time::Duration;

use nakama_schema::{
    Batch, Decision, Message, PermissionDecision, PermissionDecisionRequest, ReportingTool,
    Request, RequestBody, ResponseBody, SCHEMA_VERSION, SessionEvent,
};
use serde::Serialize;

use super::attention::ASK_USER_QUESTION;
use crate::deadline::Budgets;
use crate::transport;

/// The hook whose stdout Claude Code reads as a permission decision (PRD 04 FR-4).
pub const HOOK: &str = "PermissionRequest";

/// What `PermissionRequest` prints for no decision: Claude Code then shows (or keeps showing) its
/// own prompt. Empty stdout does the same (RPL-P1), so a run the watchdog or a signal ends still
/// falls through; the helper prints this on every path it controls.
pub const NO_DECISION: &[u8] = b"{}";

/// What Claude is told when the user denies a call from Nakama. Claude reports it word for word.
pub const DENY_MESSAGE: &str = "The user denied this tool call from Nakama.";

/// Environment variable that replaces the hold time with its value in milliseconds, in debug
/// builds only, so tests of a hold nobody answers end in seconds. Release builds ignore it.
#[cfg(debug_assertions)]
pub const HOLD_ENV: &str = "NAKAMA_PERMISSION_HOLD_MS";

/// How long past the hold the watchdog waits before it ends the run: the hold's own read timeout
/// ends it first.
const WATCHDOG_MARGIN: Duration = Duration::from_secs(1);

/// What a `PermissionRequest` is held for.
///
/// Only permissions for now. Answering an `AskUserQuestion` from Nakama (allow with
/// `updatedInput` carrying the chosen answers) is planned as a second kind, once a probe confirms
/// the output: it needs its own request kind, and its own output in [`decision_output`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A permission to run one tool call: allow or deny.
    Permission,
}

/// What the helper holds a `PermissionRequest` from `tool` for `tool_name` for, or `None` to
/// print [`NO_DECISION`] at once.
pub fn hold_for(tool: &ReportingTool, tool_name: Option<&str>) -> Option<Hold> {
    match (tool, tool_name) {
        // Bypass mode never fires `PermissionRequest` (RPL-P1), so whatever fires it shows a prompt.
        (ReportingTool::ClaudeCode, Some(name)) if name != ASK_USER_QUESTION => {
            Some(Hold::Permission)
        }
        _ => None,
    }
}

/// How long a request is held: as long as Claude Code lets the hook run
/// ([`nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`]), or, in debug builds only, the
/// value of [`HOLD_ENV`].
pub fn hold_time() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var(HOLD_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    Duration::from_secs(u64::from(
        nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS,
    ))
}

/// Sends `event` (the attention) with a `permission_decision` request for it to the socket at
/// `path`, and waits up to `wait` for the app's decision. Returns what to print: the decision
/// output for allow or deny, `None` for anything else (undecided, rejected, no app, no answer).
pub fn hold(
    path: PathBuf,
    event: SessionEvent,
    budgets: &Budgets,
    wait: Duration,
) -> Option<Vec<u8>> {
    let request = request(&event.id, super::event_id(), wait);
    let id = request.id.clone();
    let batch = Batch::with_request(vec![Message::SessionEvent(event)], request);
    // The hold outlasts the run's usual budget by design.
    crate::watchdog::extend(budgets.connect + budgets.write + wait + WATCHDOG_MARGIN);
    let response = transport::exchange(path, &batch, budgets, wait)?;
    if response.id != id {
        return None;
    }
    match response.body {
        ResponseBody::PermissionDecision(PermissionDecision { decision }) => {
            decision_output(decision)
        }
        ResponseBody::Rejected(_) => None,
    }
}

/// The request asking the app to decide on the attention event `event_id`, waiting `wait`.
fn request(event_id: &str, id: String, wait: Duration) -> Request {
    Request {
        schema_version: SCHEMA_VERSION,
        id,
        timeout_ms: u32::try_from(wait.as_millis()).unwrap_or(u32::MAX),
        body: RequestBody::PermissionDecision(PermissionDecisionRequest {
            event_id: event_id.to_owned(),
        }),
    }
}

/// Claude Code's `PermissionRequest` output for `decision` (RPL-P1), or `None` for
/// [`Decision::Undecided`]. Allow never carries `updatedPermissions`, so it is for this call only,
/// and deny never carries `interrupt`, so Claude goes on with the turn.
pub fn decision_output(decision: Decision) -> Option<Vec<u8>> {
    let decision = match decision {
        Decision::Allow => Behavior::Allow,
        Decision::Deny => Behavior::Deny {
            message: DENY_MESSAGE,
        },
        Decision::Undecided => return None,
    };
    serde_json::to_vec(&Output {
        hook_specific_output: Specific {
            hook_event_name: HOOK,
            decision,
        },
    })
    .ok()
}

/// Claude Code's hook output, as much of it as a decision needs.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    hook_specific_output: Specific,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Specific {
    hook_event_name: &'static str,
    decision: Behavior,
}

#[derive(Serialize)]
#[serde(tag = "behavior", rename_all = "lowercase")]
enum Behavior {
    Allow,
    Deny { message: &'static str },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact outputs RPL-P1 saw Claude Code honour.
    #[test]
    fn outputs_match_what_claude_code_honours() {
        assert_eq!(
            String::from_utf8(decision_output(Decision::Allow).unwrap()).unwrap(),
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#
        );
        assert_eq!(
            String::from_utf8(decision_output(Decision::Deny).unwrap()).unwrap(),
            format!(
                r#"{{"hookSpecificOutput":{{"hookEventName":"PermissionRequest","decision":{{"behavior":"deny","message":"{DENY_MESSAGE}"}}}}}}"#
            )
        );
        assert_eq!(decision_output(Decision::Undecided), None);
    }

    /// PRD 09 FR-3: nothing printed can write a permission rule.
    #[test]
    fn no_output_writes_a_rule() {
        for decision in [Decision::Allow, Decision::Deny] {
            let text = String::from_utf8(decision_output(decision).unwrap()).unwrap();
            for field in ["updatedPermissions", "addRules", "destination", "interrupt"] {
                assert!(!text.contains(field), "{decision:?}: {text}");
            }
        }
    }

    #[test]
    fn only_claude_codes_permissions_are_held() {
        let claude = ReportingTool::ClaudeCode;
        assert_eq!(hold_for(&claude, Some("Bash")), Some(Hold::Permission));
        assert_eq!(
            hold_for(&claude, Some("mcp__server__tool")),
            Some(Hold::Permission)
        );
        assert_eq!(hold_for(&claude, Some(ASK_USER_QUESTION)), None);
        assert_eq!(hold_for(&claude, None), None);
        for tool in [
            ReportingTool::ClaudeCodeBackgroundJob,
            ReportingTool::OtherAgent {
                name: "other".into(),
            },
            ReportingTool::Unknown { process_name: None },
        ] {
            assert_eq!(hold_for(&tool, Some("Bash")), None, "{tool:?}");
        }
    }

    #[test]
    fn the_request_names_the_attention_and_the_hold() {
        let request = request("event-1", "request-1".into(), Duration::from_hours(24));
        assert_eq!(request.timeout_ms, 86_400_000);
        assert_eq!(request.id, "request-1");
        assert_eq!(
            request.body,
            RequestBody::PermissionDecision(PermissionDecisionRequest {
                event_id: "event-1".into()
            })
        );
        let huge = super::request("e", "r".into(), Duration::from_secs(u64::MAX / 2));
        assert_eq!(huge.timeout_ms, u32::MAX);
    }

    /// The hold is the installed hook's timeout, which the app's ceiling matches.
    #[test]
    fn the_hold_is_the_installed_timeout() {
        assert_eq!(
            Duration::from_secs(u64::from(
                nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS
            )),
            Duration::from_millis(u64::from(nakama_schema::limits::MAX_REQUEST_WAIT_MS))
        );
    }
}
