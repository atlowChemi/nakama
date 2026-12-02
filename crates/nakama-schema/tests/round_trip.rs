//! Every event kind round-trips through serde unchanged (PRD 02 AC-1), and the body stays nested
//! under `body` (FR-2).

mod common;

use std::collections::BTreeSet;

use nakama_schema::{
    AttentionRequest, AttentionRequested, Batch, EventBody, Message, Plan, PlanStep,
    PlanStepStatus, QuestionOrigin, ReportingTool, SessionEvent, SessionStarted, TurnFinished,
};
use serde_json::{Value, json};

fn round_trip(event: &SessionEvent) {
    let json = serde_json::to_string(event).expect("serializes");
    let back: SessionEvent = serde_json::from_str(&json).expect("deserializes");
    assert_eq!(&back, event, "round trip changed {json}");
}

#[test]
fn every_kind_round_trips_with_all_fields() {
    for (index, body) in common::bodies().into_iter().enumerate() {
        round_trip(&common::event(&format!("event-{index}"), body));
    }
}

#[test]
fn every_kind_round_trips_with_only_required_fields() {
    let minimal = [
        EventBody::SessionStarted(SessionStarted::default()),
        EventBody::SessionUpdated(nakama_schema::SessionUpdated::default()),
        EventBody::SessionEnded(nakama_schema::SessionEnded::default()),
        EventBody::TurnStarted(nakama_schema::TurnStarted::default()),
        EventBody::ToolStarted(nakama_schema::ToolStarted {
            tool_use_id: None,
            tool_name: "Read".to_owned(),
            summary: None,
            ..Default::default()
        }),
        EventBody::ToolFinished(nakama_schema::ToolFinished {
            tool_use_id: None,
            tool_name: "Read".to_owned(),
            outcome: nakama_schema::ToolOutcome::Succeeded,
            child_session: None,
            ..Default::default()
        }),
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: None,
            },
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }),
        EventBody::AttentionResolved(nakama_schema::AttentionResolved::default()),
        EventBody::TurnFinished(TurnFinished::default()),
        EventBody::TurnFailed(nakama_schema::TurnFailed::default()),
    ];
    for (index, body) in minimal.into_iter().enumerate() {
        let mut event = common::event(&format!("event-{index}"), body);
        event.pid = None;
        event.cwd = None;
        event.project_dir = None;
        event.host_session_id = None;
        event.host_title = None;
        event.parent_session = None;
        event.inbox_socket = None;
        round_trip(&event);

        let value = serde_json::to_value(&event).expect("serializes");
        for absent in [
            "pid",
            "cwd",
            "project_dir",
            "host_session_id",
            "host_title",
            "parent_session",
            "inbox_socket",
        ] {
            assert!(value.get(absent).is_none(), "{absent} should be omitted");
        }
    }
}

#[test]
fn bodies_cover_all_ten_kinds() {
    let kinds: BTreeSet<&str> = common::bodies().iter().map(EventBody::kind).collect();
    let expected: BTreeSet<&str> = [
        "session.started",
        "session.updated",
        "session.ended",
        "turn.started",
        "tool.started",
        "tool.finished",
        "attention.requested",
        "attention.resolved",
        "turn.finished",
        "turn.failed",
    ]
    .into_iter()
    .collect();
    assert_eq!(kinds, expected);
}

#[test]
fn kind_matches_the_serialized_tag() {
    for body in common::bodies() {
        let value = serde_json::to_value(&body).expect("serializes");
        assert_eq!(value["kind"], body.kind());
        // The kind alone serializes to the same tag.
        assert_eq!(
            serde_json::to_value(body.event_kind()).expect("serializes"),
            value["kind"]
        );
    }
}

#[test]
fn body_is_nested_under_body_not_flattened() {
    let event = common::event(
        "event-1",
        EventBody::TurnFinished(TurnFinished {
            last_message_preview: Some("Done.".to_owned()),
            ..TurnFinished::default()
        }),
    );
    let value = serde_json::to_value(&event).expect("serializes");
    let envelope = value.as_object().expect("an object");

    let keys: BTreeSet<&str> = envelope.keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = [
        "schema_version",
        "id",
        "timestamp_us",
        "session",
        "tool",
        "pid",
        "cwd",
        "project_dir",
        "host_session_id",
        "host_title",
        "parent_session",
        "inbox_socket",
        "body",
    ]
    .into_iter()
    .collect();
    assert_eq!(keys, expected, "only envelope fields at the top level");
    assert!(envelope.get("kind").is_none());
    assert!(envelope.get("last_message_preview").is_none());

    assert_eq!(
        value["body"],
        json!({ "kind": "turn.finished", "last_message_preview": "Done." })
    );
}

#[test]
fn envelope_wire_shape() {
    let event = common::event(
        "event-1",
        EventBody::SessionStarted(SessionStarted::default()),
    );
    let value = serde_json::to_value(Message::from(event)).expect("serializes");
    assert_eq!(
        value,
        json!({
            "type": "session_event",
            "schema_version": 1,
            "id": "event-1",
            "timestamp_us": 1_795_000_000_123_456_u64,
            "session": { "source": "claude-code", "id": "session-1" },
            "tool": { "kind": "claude_code" },
            "pid": 4242,
            "cwd": "/tmp/project/src",
            "project_dir": "/tmp/project",
            "host_session_id": "local_00000000-0000-4000-8000-000000000001",
            "host_title": "Fix login bug",
            "parent_session": { "source": "claude-code", "id": "session-0" },
            "inbox_socket": "/tmp/inbox.sock",
            "body": { "kind": "session.started" }
        })
    );
}

#[test]
fn reporting_tools_round_trip() {
    let tools = [
        (ReportingTool::ClaudeCode, json!({ "kind": "claude_code" })),
        (
            ReportingTool::ClaudeCodeBackgroundJob,
            json!({ "kind": "claude_code_background_job" }),
        ),
        (
            ReportingTool::OtherAgent {
                name: "Devin".to_owned(),
            },
            json!({ "kind": "other_agent", "name": "Devin" }),
        ),
        (
            ReportingTool::Unknown {
                process_name: Some("some-cli".to_owned()),
            },
            json!({ "kind": "unknown", "process_name": "some-cli" }),
        ),
        (
            ReportingTool::Unknown { process_name: None },
            json!({ "kind": "unknown" }),
        ),
    ];
    for (tool, expected) in tools {
        assert_eq!(serde_json::to_value(&tool).expect("serializes"), expected);
        let mut event = common::event(
            "event-1",
            EventBody::SessionStarted(SessionStarted::default()),
        );
        event.tool = tool;
        round_trip(&event);
    }
}

#[test]
fn question_wire_shape() {
    let body = EventBody::AttentionRequested(AttentionRequested {
        tool_use_id: None,
        request: AttentionRequest::Question {
            origin: QuestionOrigin::EndOfTurn,
            question: "Ship it?".to_owned(),
            options: vec![nakama_schema::AttentionOption {
                label: "Yes".to_owned(),
                description: None,
            }],
            multi_select: false,
        },
        prompt_id: None,
        agent_id: None,
        input_digest: None,
        mcp_server: None,
        reminder: false,
    });
    assert_eq!(
        serde_json::to_value(&body).expect("serializes"),
        json!({
            "kind": "attention.requested",
            "request": {
                "type": "question",
                "origin": "end_of_turn",
                "question": "Ship it?",
                "options": [{ "label": "Yes" }],
                "multi_select": false
            }
        })
    );
}

#[test]
fn unknown_kind_is_rejected() {
    let mut value = serde_json::to_value(common::event(
        "event-1",
        EventBody::SessionStarted(SessionStarted::default()),
    ))
    .expect("serializes");
    value["body"]["kind"] = Value::from("session.exploded");
    assert!(serde_json::from_value::<SessionEvent>(value).is_err());
}

#[test]
fn missing_envelope_field_is_rejected() {
    for field in [
        "schema_version",
        "id",
        "timestamp_us",
        "session",
        "tool",
        "body",
    ] {
        let mut value = serde_json::to_value(common::event(
            "event-1",
            EventBody::SessionStarted(SessionStarted::default()),
        ))
        .expect("serializes");
        value.as_object_mut().expect("an object").remove(field);
        assert!(
            serde_json::from_value::<SessionEvent>(value).is_err(),
            "missing {field} should be rejected"
        );
    }
}

#[test]
fn batch_round_trips() {
    let batch = Batch::new(
        common::bodies()
            .into_iter()
            .enumerate()
            .map(|(index, body)| common::event(&format!("event-{index}"), body).into())
            .collect(),
    );
    let json = serde_json::to_string(&batch).expect("serializes");
    assert_eq!(
        serde_json::from_str::<Batch>(&json).expect("deserializes"),
        batch
    );
}

#[test]
fn plan_progress_counts_completed_steps() {
    let step = |status| PlanStep {
        content: "step".to_owned(),
        status,
    };
    let plan = Plan {
        steps: vec![
            step(PlanStepStatus::Completed),
            step(PlanStepStatus::InProgress),
            step(PlanStepStatus::Pending),
            step(PlanStepStatus::Pending),
        ],
    };
    assert_eq!(plan.progress(), (1, 4));
}
