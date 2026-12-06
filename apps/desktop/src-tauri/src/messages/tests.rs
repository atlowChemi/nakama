use std::path::PathBuf;

use nakama_schema::{EventKind, Timestamp};

use super::*;
use crate::sessions::{SessionProcess, SessionStatus, SessionSummary};

fn inbox(source: Source, liveness: Option<ProcessLiveness>, pid: Option<u32>) -> Inbox {
    Inbox {
        summary: SessionSummary {
            key: SessionKey {
                source,
                id: "s1".to_owned(),
            },
            status: SessionStatus::Idle,
            status_since: Timestamp::from_micros(1),
            title: None,
            cwd: None,
            project_dir: None,
            start_cwd: None,
            project: None,
            tool: None,
            launcher: None,
            parent: None,
            running_tool: None,
            subagents: Vec::new(),
            attention: None,
            attentions: Vec::new(),
            plan: None,
            plan_at: None,
            permission_mode: None,
            effort: None,
            process: liveness.map(|liveness| SessionProcess {
                pid: 4242,
                liveness,
            }),
            transcript_path: None,
            error: None,
            end_reason: None,
            last_prompt_preview: None,
            last_message_preview: None,
            last_message_at: None,
            unread: false,
            first_event_at: Timestamp::from_micros(1),
            last_event_at: Timestamp::from_micros(1),
            last_event_kind: EventKind::TurnFinished,
        },
        socket: Some("/tmp/cc-socks/4242.sock".to_owned()),
        pid,
    }
}

#[test]
fn only_a_running_claude_code_session_is_messaged() {
    let running = Some(ProcessLiveness::Running);
    assert_eq!(
        target(&inbox(Source::ClaudeCode, running, Some(4242))),
        Ok(4242)
    );
    assert_eq!(
        target(&inbox(Source::OpenCode, running, Some(4242))),
        Err(MessagingError::NotClaudeCode)
    );
    for liveness in [
        None,
        Some(ProcessLiveness::Exited),
        Some(ProcessLiveness::Unknown),
    ] {
        assert_eq!(
            target(&inbox(Source::ClaudeCode, liveness, Some(4242))),
            Err(MessagingError::NotLive),
            "{liveness:?}"
        );
    }
    assert_eq!(
        target(&inbox(Source::ClaudeCode, running, None)),
        Err(MessagingError::NotLive)
    );
}

#[test]
fn each_message_error_keeps_its_reason() {
    let path = || PathBuf::from("/tmp/cc-socks/4242.sock");
    let cases = [
        (MessageError::NoSocket, MessagingError::NoSocket),
        (MessageError::Empty, MessagingError::Empty),
        (
            MessageError::WrongSession(path()),
            MessagingError::WrongSession,
        ),
        (
            MessageError::SocketMissing(path()),
            MessagingError::SocketMissing,
        ),
        (MessageError::NotASocket(path()), MessagingError::NotASocket),
        (
            MessageError::NotAccepting(path()),
            MessagingError::NotAccepting,
        ),
        (MessageError::TimedOut(path()), MessagingError::TimedOut),
    ];
    for (error, want) in cases {
        assert_eq!(MessagingError::from(error), want);
    }
    assert_eq!(
        MessagingError::from(MessageError::TooLong),
        MessagingError::TooLong
    );
    // Before the write, nothing was sent; a failed write may have arrived.
    let failed = MessagingError::from(MessageError::Io(path(), std::io::Error::other("broken")));
    assert!(
        matches!(&failed, MessagingError::Failed { message } if message.contains("broken")),
        "{failed:?}"
    );
    let write = MessagingError::from(MessageError::Write(path(), std::io::Error::other("pipe")));
    assert!(
        matches!(&write, MessagingError::WriteFailed { message } if message.contains("pipe")),
        "{write:?}"
    );
}

#[test]
fn the_errors_reach_the_webview_by_kind() {
    let json = |error: MessagingError| serde_json::to_value(error).unwrap();
    assert_eq!(
        json(MessagingError::SocketMissing),
        serde_json::json!({ "kind": "socket_missing" })
    );
    assert_eq!(
        json(MessagingError::Failed {
            message: "why".to_owned()
        }),
        serde_json::json!({ "kind": "failed", "message": "why" })
    );
    assert_eq!(
        json(MessagingError::WriteFailed {
            message: "why".to_owned()
        }),
        serde_json::json!({ "kind": "write_failed", "message": "why" })
    );
    assert_eq!(
        json(MessagingError::TooLong),
        serde_json::json!({ "kind": "too_long" })
    );
}

#[test]
fn a_sent_message_carries_its_text_and_time() {
    let sent = SentMessage::from(Sent {
        id: 3,
        session_id: "s1".to_owned(),
        text: "Hello".to_owned(),
        at_ms: 1_700_000_000_000,
    });
    assert_eq!(
        serde_json::to_value(sent).unwrap(),
        serde_json::json!({ "text": "Hello", "at_ms": 1_700_000_000_000_i64 })
    );
}
