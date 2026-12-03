//! Sample events shared by the integration tests. No real prompts, paths or repository names.

use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, ChildSession,
    EventBody, Plan, PlanStep, PlanStepStatus, QuestionOrigin, ReportingTool, SCHEMA_VERSION,
    SessionEnded, SessionEvent, SessionKey, SessionStarted, SessionUpdated, Source,
    SubagentActivity, SubagentState, Timestamp, ToolFinished, ToolOutcome, ToolStarted, TurnFailed,
    TurnFinished, TurnStarted,
};

/// A session event with every envelope field set, carrying `body`.
pub fn event(id: &str, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(1_795_000_000_123_456),
        session: SessionKey {
            source: Source::ClaudeCode,
            id: "session-1".to_owned(),
        },
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/tmp/project/src".to_owned()),
        project_dir: Some("/tmp/project".to_owned()),
        host_session_id: Some("local_00000000-0000-4000-8000-000000000001".to_owned()),
        host_title: Some("Fix login bug".to_owned()),
        parent_session: Some(SessionKey {
            source: Source::ClaudeCode,
            id: "session-0".to_owned(),
        }),
        inbox_socket: Some("/tmp/inbox.sock".to_owned()),
        body,
    }
}

/// One body of every kind, each with its optional fields filled in.
pub fn bodies() -> Vec<EventBody> {
    vec![
        EventBody::SessionStarted(SessionStarted {
            title: Some("Fix the parser".to_owned()),
            source: Some("startup".to_owned()),
            transcript_path: Some("/tmp/transcript.jsonl".to_owned()),
            permission_mode: Some("default".to_owned()),
            effort: Some("high".to_owned()),
        }),
        EventBody::SessionUpdated(SessionUpdated {
            title: Some("Fix the parser".to_owned()),
            transcript_path: None,
            permission_mode: Some("plan".to_owned()),
            effort: None,
            plan: Some(Plan {
                steps: vec![
                    PlanStep {
                        content: "Read the code".to_owned(),
                        status: PlanStepStatus::Completed,
                    },
                    PlanStep {
                        content: "Write the fix".to_owned(),
                        status: PlanStepStatus::InProgress,
                    },
                    PlanStep {
                        content: "Run the tests".to_owned(),
                        status: PlanStepStatus::Pending,
                    },
                ],
            }),
            subagent: Some(SubagentActivity {
                agent_id: "agent-1".to_owned(),
                agent_type: Some("explore".to_owned()),
                state: SubagentState::Started,
            }),
            plan_change: None,
        }),
        EventBody::SessionEnded(SessionEnded {
            reason: Some("logout".to_owned()),
        }),
        EventBody::TurnStarted(TurnStarted {
            prompt_id: Some("prompt-1".to_owned()),
            prompt_preview: Some("Please fix the failing test…".to_owned()),
            title: Some("Fix the parser".to_owned()),
            permission_mode: Some("default".to_owned()),
            effort: Some("medium".to_owned()),
            task_notification: false,
        }),
        EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some("tool-1".to_owned()),
            tool_name: "Bash".to_owned(),
            summary: Some("cargo test".to_owned()),
            ..Default::default()
        }),
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("tool-1".to_owned()),
            tool_name: "Bash".to_owned(),
            outcome: ToolOutcome::Failed,
            child_session: Some(ChildSession {
                host_session_id: "local_00000000-0000-4000-8000-000000000002".to_owned(),
                title: Some("Write the docs".to_owned()),
            }),
            ..Default::default()
        }),
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: Some("tool-2".to_owned()),
            request: AttentionRequest::Question {
                origin: QuestionOrigin::AskUserQuestion,
                question: "Which approach?".to_owned(),
                options: vec![
                    AttentionOption {
                        label: "Rewrite".to_owned(),
                        description: Some("Start over".to_owned()),
                    },
                    AttentionOption {
                        label: "Patch".to_owned(),
                        description: None,
                    },
                ],
                multi_select: false,
            },
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }),
        EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: Some("tool-2".to_owned()),
            ..Default::default()
        }),
        EventBody::TurnFinished(TurnFinished {
            last_message_preview: Some("The tests pass now.".to_owned()),
            ..TurnFinished::default()
        }),
        EventBody::TurnFailed(TurnFailed {
            error: Some("rate_limit".to_owned()),
        }),
    ]
}

/// A permission request as the hook helper sends it: the `attention.requested` event, and a
/// `permission_decision` request naming it.
#[allow(dead_code, reason = "not every test binary sends requests")]
pub fn permission_request(request_id: &str) -> nakama_schema::Batch {
    let attention = event(
        "attention-1",
        EventBody::AttentionRequested(AttentionRequested {
            request: AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: Some("cargo clean".to_owned()),
                message: None,
            },
            prompt_id: Some("prompt-1".to_owned()),
            input_digest: Some("0".repeat(nakama_schema::INPUT_DIGEST_HEX)),
            ..AttentionRequested::new(AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: None,
            })
        }),
    );
    nakama_schema::Batch::with_request(
        vec![attention.into()],
        nakama_schema::Request {
            schema_version: SCHEMA_VERSION,
            id: request_id.to_owned(),
            timeout_ms: 20_000,
            body: nakama_schema::RequestBody::PermissionDecision(
                nakama_schema::PermissionDecisionRequest {
                    event_id: "attention-1".to_owned(),
                },
            ),
        },
    )
}
