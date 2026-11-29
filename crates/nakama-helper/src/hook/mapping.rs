//! From a hook payload to a schema event: the one place that decides what leaves the session.
//!
//! **Placeholder (HKH-1).** This skeleton forwards only the session id and working directory from
//! the payload, as an empty `session.updated`, so the transport can be tested end to end. HKH-2
//! replaces this module with the real hook mapping table and field allowlist (PRD 04 FR-2, FR-7):
//! keep every read of the payload in this module.

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey, SessionUpdated, Source,
    Timestamp,
};
use serde_json::Value;

/// Envelope fields that come from the helper's own process, not from the payload.
#[derive(Debug)]
pub struct Envelope {
    /// The new event's id.
    pub id: String,
    /// When the helper saw the hook.
    pub timestamp: Timestamp,
    /// The agent's PID: the helper's parent (PRD 04 FR-5).
    pub pid: u32,
    /// The session's inbox socket path (PRD 04 FR-6).
    pub inbox_socket: Option<String>,
}

/// Maps one hook payload to the event to send, or `None` to send nothing.
///
/// Placeholder: every hook becomes an empty `session.updated` for the payload's session. A payload
/// without a `session_id` string sends nothing, since the event could not be tied to a session.
/// `_hook_name` is unused until HKH-2 maps each hook to its own event.
pub fn to_event(_hook_name: &str, payload: &Value, envelope: Envelope) -> Option<SessionEvent> {
    let session_id = payload
        .get("session_id")?
        .as_str()
        .filter(|id| !id.is_empty())?;
    let cwd = payload
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: envelope.id,
        timestamp: envelope.timestamp,
        session: SessionKey {
            source: Source::ClaudeCode,
            id: session_id.to_owned(),
        },
        // Tool detection (FR-12, FR-13) arrives with a later task.
        tool: ReportingTool::ClaudeCode,
        pid: Some(envelope.pid),
        cwd,
        parent_session: None,
        inbox_socket: envelope.inbox_socket,
        body: EventBody::SessionUpdated(SessionUpdated::default()),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn envelope() -> Envelope {
        Envelope {
            id: "event-1".into(),
            timestamp: Timestamp::from_micros(1),
            pid: 42,
            inbox_socket: Some("/tmp/inbox.sock".into()),
        }
    }

    #[test]
    fn carries_session_cwd_pid_and_inbox() {
        let payload = json!({"session_id": "abc", "cwd": "/work", "prompt": "secret"});
        let event = to_event("UserPromptSubmit", &payload, envelope()).unwrap();
        assert_eq!(event.session.id, "abc");
        assert_eq!(event.session.source, Source::ClaudeCode);
        assert_eq!(event.cwd.as_deref(), Some("/work"));
        assert_eq!(event.pid, Some(42));
        assert_eq!(event.inbox_socket.as_deref(), Some("/tmp/inbox.sock"));
        assert!(!serde_json::to_string(&event).unwrap().contains("secret"));
    }

    #[test]
    fn needs_a_session_id() {
        for payload in [
            json!({}),
            json!({"session_id": ""}),
            json!({"session_id": 7}),
            json!({"cwd": "/work"}),
        ] {
            assert!(
                to_event("Stop", &payload, envelope()).is_none(),
                "{payload}"
            );
        }
    }
}
