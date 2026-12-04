//! Golden tests for the hook mapping (PRD 04 AC-1, AC-2, AC-7).
//!
//! Each fixture in `tests/fixtures/claude-code/` is a sanitized hook payload named after its hook
//! (`PreToolUse-Bash.json` is a `PreToolUse` payload); next to it, `<name>.event.json` is the
//! event it must produce. Every value the helper must never forward contains `PRIVATE`. Run with
//! `UPDATE_GOLDEN=1` to rewrite the expected events after a deliberate change, and review the
//! diff.
//!
//! The `PostToolUse-start_session*` fixtures carry Claude Desktop's verified response sentences
//! (`Started session "…" (session_id: …, name: …). …` and `Proposed "…" (task_id: …). …`).
//! `PostToolUse-hand_off_guessed` is a guess: `hand_off_to_session`'s response was not recorded,
//! and is assumed to use the same sentence.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use nakama_schema::framing::encode_batch;
use nakama_schema::limits::{ELLIPSIS, HOST_TITLE_CHARS, PROMPT_PREVIEW_CHARS};
use nakama_schema::{
    AttentionRequest, AttentionRequested, AttentionResolved, Batch, EventBody, PlanChange,
    PlanStepStatus, QuestionOrigin, ReportingTool, SubagentActivity, SubagentState, ToolOutcome,
};
use serde_json::{Value, json};

use super::*;
use crate::hook::parse_payload;

/// Every hook the helper maps (PRD 04 AC-1: each has at least one fixture).
const MAPPED_HOOKS: [&str; 14] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "StopFailure",
    "SessionEnd",
    "PermissionRequest",
    "Notification",
    "Elicitation",
    "ElicitationResult",
    "SubagentStart",
    "SubagentStop",
];

/// Marks every fixture value that must never be forwarded.
const PRIVATE: &str = "PRIVATE";

/// The fields an event may carry (PRD 04 AC-7), as paths from the event's root. Body fields are
/// listed per kind.
const ENVELOPE_FIELDS: [&str; 13] = [
    "schema_version",
    "id",
    "timestamp_us",
    "session.source",
    "session.id",
    "tool.kind",
    "pid",
    "cwd",
    "project_dir",
    "host_session_id",
    "host_title",
    "inbox_socket",
    "body.kind",
];

fn body_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "session.started" => &[
            "title",
            "source",
            "transcript_path",
            "permission_mode",
            "effort",
        ],
        "session.updated" => &[
            "title",
            "transcript_path",
            "permission_mode",
            "effort",
            "subagent.agent_id",
            "subagent.agent_type",
            "subagent.state",
            "plan.steps",
            "plan_change.advance",
            "plan_change.done",
            "plan_change.start",
        ],
        "turn.started" => &[
            "prompt_id",
            "prompt_preview",
            "title",
            "permission_mode",
            "effort",
            "task_notification",
        ],
        "tool.started" => &[
            "tool_use_id",
            "tool_name",
            "summary",
            "prompt_id",
            "agent_id",
            "input_digest",
            "folders",
        ],
        "tool.finished" => &[
            "tool_use_id",
            "tool_name",
            "outcome",
            "child_session.host_session_id",
            "child_session.title",
            "agent_id",
            "background_agent",
        ],
        "attention.requested" => &[
            "tool_use_id",
            "prompt_id",
            "agent_id",
            "input_digest",
            "mcp_server",
            "reminder",
            "request.type",
            "request.tool_name",
            "request.summary",
            "request.message",
            "request.origin",
            "request.question",
            "request.options",
            "request.multi_select",
        ],
        "attention.resolved" => &["prompt_id", "mcp_server"],
        "turn.finished" => &["last_message_preview", "background_subagents"],
        "turn.failed" => &["error"],
        "session.ended" => &["reason"],
        _ => &[],
    }
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-code")
}

/// Every payload fixture: (file stem, hook name, payload bytes).
fn fixtures() -> Vec<(String, String, Vec<u8>)> {
    let mut fixtures: Vec<_> = fs::read_dir(fixtures_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "json")
                && !path.to_string_lossy().ends_with(".event.json")
        })
        .map(|path| {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let hook = stem.split('-').next().unwrap().to_owned();
            (stem, hook, fs::read(&path).unwrap())
        })
        .collect();
    fixtures.sort();
    fixtures
}

fn envelope() -> Envelope {
    Envelope {
        id: "00000000000000000000000000000001".into(),
        timestamp: Timestamp::from_micros(1_764_400_000_000_000),
        origin: Origin {
            tool: ReportingTool::ClaudeCode,
            pid: 4242,
            project_dir: Some("/work/project".into()),
            host_session_id: Some("local_00000000-0000-4000-8000-000000000001".into()),
            host_title: Some("Fix flaky test".into()),
            parent_session: None,
            inbox_socket: Some("/tmp/cc-socks/4242.sock".into()),
        },
        entrypoint: Some("cli".into()),
    }
}

fn map(hook_name: &str, payload: &[u8]) -> Option<SessionEvent> {
    to_event(
        hook_name,
        parse_payload(&mut payload.to_vec()).unwrap(),
        envelope(),
    )
}

fn map_json(hook_name: &str, payload: &Value) -> Option<SessionEvent> {
    map(hook_name, payload.to_string().as_bytes())
}

/// Every path to a leaf value in `value`, joined with dots.
fn leaf_paths(value: &Value, prefix: &str, paths: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                leaf_paths(child, &path, paths);
            }
        }
        _ => {
            paths.insert(prefix.to_owned());
        }
    }
}

/// Fails if `event` carries a field outside the allowlist or anything marked [`PRIVATE`]
/// (PRD 04 AC-7).
fn assert_only_allowlisted(event: &SessionEvent, context: &str) {
    let value = serde_json::to_value(event).unwrap();
    let mut paths = BTreeSet::new();
    leaf_paths(&value, "", &mut paths);
    let allowed: BTreeSet<String> = ENVELOPE_FIELDS
        .iter()
        .map(|field| (*field).to_owned())
        .chain(
            body_fields(event.body.kind())
                .iter()
                .map(|field| format!("body.{field}")),
        )
        .collect();
    let outside: Vec<_> = paths.difference(&allowed).collect();
    assert!(
        outside.is_empty(),
        "{context}: fields outside the allowlist: {outside:?}"
    );
    let text = value.to_string();
    assert!(
        !text.contains(PRIVATE),
        "{context}: forwarded private data: {text}"
    );
}

#[test]
fn golden_events_for_every_fixture() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let fixtures = fixtures();
    for hook in MAPPED_HOOKS {
        assert!(
            fixtures
                .iter()
                .any(|(_, fixture_hook, _)| fixture_hook == hook),
            "no fixture for {hook}"
        );
    }
    for (stem, hook, payload) in fixtures {
        let event = map(&hook, &payload).unwrap_or_else(|| panic!("{stem}: no event"));
        let actual = serde_json::to_value(&event).unwrap();
        let expected_path = fixtures_dir().join(format!("{stem}.event.json"));
        if update {
            let mut text = serde_json::to_string_pretty(&actual).unwrap();
            text.push('\n');
            fs::write(&expected_path, text).unwrap();
            continue;
        }
        let expected: Value = serde_json::from_slice(
            &fs::read(&expected_path)
                .unwrap_or_else(|error| panic!("{}: {error}", expected_path.display())),
        )
        .unwrap();
        assert_eq!(actual, expected, "{stem}");
    }
}

#[test]
fn every_fixture_forwards_only_allowlisted_fields() {
    for (stem, hook, payload) in fixtures() {
        let event = map(&hook, &payload).unwrap();
        assert_only_allowlisted(&event, &stem);
    }
}

#[test]
fn unknown_fields_and_types_never_leave() {
    let payload = json!({
        "session_id": "s",
        "cwd": "/work",
        "transcript_path": "/t.jsonl",
        "permission_mode": "default",
        "effort": {"level": "PRIVATE-effort"},
        "session_title": ["PRIVATE-title"],
        "prompt_id": 7,
        "prompt": "hello",
        "tool_name": "Bash",
        "tool_use_id": "toolu_1",
        "tool_input": {"command": "ls", "secret": "PRIVATE-input"},
        "tool_response": {"stdout": "PRIVATE-output"},
        "notification_type": "permission_prompt",
        "mcp_server_name": "server",
        "agent_id": "agent-1",
        "agent_type": "general-purpose",
        "permission_suggestions": [{"PRIVATE": "PRIVATE-rule"}],
        "requested_schema": {"properties": {"PRIVATE-field": {"description": "PRIVATE"}}},
        "action": "accept",
        "content": {"PRIVATE": "PRIVATE-answer"},
        "last_assistant_message": "done",
        "error": "rate_limit",
        "reason": "clear",
        "PRIVATE-field": "PRIVATE-value",
        "nested": {"PRIVATE": {"deeper": ["PRIVATE"]}},
    });
    for hook in MAPPED_HOOKS {
        let event = map_json(hook, &payload).unwrap_or_else(|| panic!("{hook}: no event"));
        assert_only_allowlisted(&event, hook);
    }
}

#[test]
fn large_tool_output_is_stripped() {
    // PRD 04 AC-2: 1 MB of command output produces an event under 4 KB with none of it.
    let output = format!("{PRIVATE}-output\n").repeat(70_000);
    assert!(output.len() >= 1024 * 1024);
    let payload = json!({
        "session_id": "00000000-0000-4000-8000-000000000001",
        "transcript_path": "/work/.claude/session.jsonl",
        "cwd": "/work/project",
        "hook_event_name": "PostToolUse",
        "tool_name": "Bash",
        "tool_input": {"command": "cat big.log"},
        "tool_response": {"stdout": output, "stderr": output, "interrupted": false},
        "tool_use_id": "toolu_0001",
    });
    let event = map_json("PostToolUse", &payload).unwrap();
    let line = encode_batch(&Batch::from(event.clone())).unwrap();
    assert!(line.len() < 4096, "{} bytes", line.len());
    assert!(!String::from_utf8(line).unwrap().contains(PRIVATE));
    assert_only_allowlisted(&event, "PostToolUse");
}

#[test]
fn prompt_preview_is_cut_and_the_rest_never_leaves() {
    let prompt = format!("{} {PRIVATE}", "word ".repeat(PROMPT_PREVIEW_CHARS));
    let event = map_json(
        "UserPromptSubmit",
        &json!({"session_id": "s", "prompt": prompt}),
    )
    .unwrap();
    let EventBody::TurnStarted(body) = &event.body else {
        panic!("{event:?}");
    };
    let preview = body.prompt_preview.as_deref().unwrap();
    assert_eq!(preview.chars().count(), PROMPT_PREVIEW_CHARS);
    assert!(preview.ends_with(ELLIPSIS));
    assert_only_allowlisted(&event, "UserPromptSubmit");
}

#[test]
fn last_message_preview_is_cut() {
    let message = format!("{}{PRIVATE}", "é".repeat(600));
    let event = map_json(
        "Stop",
        &json!({"session_id": "s", "last_assistant_message": message}),
    )
    .unwrap();
    let EventBody::TurnFinished(body) = &event.body else {
        panic!("{event:?}");
    };
    let preview = body.last_message_preview.as_deref().unwrap();
    assert_eq!(preview, format!("{}{ELLIPSIS}", "é".repeat(499)));
    assert_only_allowlisted(&event, "Stop");
}

#[test]
fn tool_hooks_need_a_tool_name() {
    for hook in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
        for payload in [
            json!({"session_id": "s", "tool_use_id": "toolu_1"}),
            json!({"session_id": "s", "tool_name": "", "tool_use_id": "toolu_1"}),
            json!({"session_id": "s", "tool_name": 7, "tool_use_id": "toolu_1"}),
        ] {
            assert!(map_json(hook, &payload).is_none(), "{hook} {payload}");
        }
    }
}

#[test]
fn tool_finished_outcome_follows_the_hook() {
    let payload = json!({"session_id": "s", "tool_name": "Read", "tool_use_id": "toolu_1"});
    for (hook, outcome) in [
        ("PostToolUse", ToolOutcome::Succeeded),
        ("PostToolUseFailure", ToolOutcome::Failed),
    ] {
        let EventBody::ToolFinished(body) = map_json(hook, &payload).unwrap().body else {
            panic!("{hook}");
        };
        assert_eq!(body.outcome, outcome);
        assert_eq!(body.tool_use_id.as_deref(), Some("toolu_1"));
    }
}

#[test]
fn unmapped_hooks_send_nothing() {
    let payload = json!({"session_id": "s", "tool_name": "Bash", "message": "x"});
    for hook in [
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "PreCompact",
        "PostCompact",
        "PostToolBatch",
        "ElicitationResult",
        "stop",
        "",
    ] {
        assert!(map_json(hook, &payload).is_none(), "{hook}");
    }
}

#[test]
fn needs_a_session_id() {
    for payload in [
        json!({}),
        json!({"session_id": ""}),
        json!({"session_id": "  "}),
        json!({"session_id": 7}),
        json!({"session_id": null}),
        json!({"cwd": "/work"}),
    ] {
        for hook in MAPPED_HOOKS {
            assert!(map_json(hook, &payload).is_none(), "{hook} {payload}");
        }
    }
}

#[test]
fn the_project_folder_comes_from_the_environment_and_cwd_from_the_payload() {
    // After `cd apps/desktop`, Claude Code's payload `cwd` follows the shell while
    // `CLAUDE_PROJECT_DIR` stays at the folder the session was started in.
    let payload = json!({
        "session_id": "abc",
        "cwd": "/work/project/apps/desktop",
        "notification_type": "permission_prompt",
        "mcp_server_name": "server",
        "agent_id": "agent-1",
        "agent_type": "general-purpose",
    });
    for hook in MAPPED_HOOKS {
        let mut payload = payload.clone();
        payload["tool_name"] = json!("Bash");
        let event = map_json(hook, &payload).unwrap();
        assert_eq!(
            event.cwd.as_deref(),
            Some("/work/project/apps/desktop"),
            "{hook}"
        );
        assert_eq!(
            event.project_dir.as_deref(),
            Some("/work/project"),
            "{hook}"
        );
    }

    // A payload field of that name is not read: only the environment says where the project is.
    let without = to_event(
        "Stop",
        parse_payload(
            &mut br#"{"session_id": "abc", "cwd": "/work", "project_dir": "/PRIVATE"}"#.to_vec(),
        )
        .unwrap(),
        {
            let mut envelope = envelope();
            envelope.origin.project_dir = None;
            envelope
        },
    )
    .unwrap();
    assert_eq!(without.project_dir, None);
    assert_eq!(without.cwd.as_deref(), Some("/work"));
}

#[test]
fn carries_the_envelope() {
    let event = map_json("Stop", &json!({"session_id": "abc", "cwd": "/work"})).unwrap();
    assert_eq!(event.session.id, "abc");
    assert_eq!(event.session.source, Source::ClaudeCode);
    assert_eq!(event.tool, ReportingTool::ClaudeCode);
    assert_eq!(event.cwd.as_deref(), Some("/work"));
    assert_eq!(event.project_dir.as_deref(), Some("/work/project"));
    assert_eq!(event.pid, Some(4242));
    assert_eq!(
        event.inbox_socket.as_deref(),
        Some("/tmp/cc-socks/4242.sock")
    );
    assert_eq!(event.schema_version, SCHEMA_VERSION);
    assert_eq!(event.parent_session, None);
}

#[test]
fn session_start_by_source() {
    // A compaction can fire `SessionStart` mid-turn; `session.started` would end the turn.
    for (source, kind) in [
        (Some("startup"), "session.started"),
        (Some("resume"), "session.started"),
        (Some("clear"), "session.started"),
        (None, "session.started"),
        (Some("compact"), "session.updated"),
    ] {
        let mut payload = json!({
            "session_id": "s",
            "transcript_path": "/t.jsonl",
            "permission_mode": "plan",
            "effort": "high",
            "session_title": "Title",
            "model": "PRIVATE-model",
        });
        if let Some(source) = source {
            payload["source"] = json!(source);
        }
        let event = map_json("SessionStart", &payload).unwrap();
        assert_eq!(event.body.kind(), kind, "{source:?}");
        assert_only_allowlisted(&event, kind);
        let body = serde_json::to_value(&event.body).unwrap();
        for (field, value) in [
            ("title", "Title"),
            ("transcript_path", "/t.jsonl"),
            ("permission_mode", "plan"),
            ("effort", "high"),
        ] {
            assert_eq!(body[field], value, "{source:?} {field}");
        }
    }
}

#[test]
fn a_lone_surrogate_costs_only_that_character() {
    // `JSON.stringify` writes `\ud83d` alone when it slices text inside an emoji.
    let payload = br#"{"session_id": "s", "last_assistant_message": "ok \ud83d",
        "tool_response": {"stdout": "\udc00 PRIVATE"}, "error": "\ud83d"}"#;
    let event = map("Stop", payload).unwrap();
    let EventBody::TurnFinished(body) = &event.body else {
        panic!("{event:?}");
    };
    assert_eq!(body.last_message_preview.as_deref(), Some("ok \u{fffd}"));

    let payload = br#"{"session_id": "s", "tool_name": "Bash",
        "tool_input": {"command": "echo \ud83d\ude00 \ud83d"}}"#;
    let EventBody::ToolStarted(body) = map("PreToolUse", payload).unwrap().body else {
        panic!("PreToolUse");
    };
    assert_eq!(body.summary.as_deref(), Some("echo \u{1f600} \u{fffd}"));
}

#[test]
fn large_tool_input_is_stripped() {
    // AC-2 on the input side: a file's content or a multi-edit's strings never leave.
    let content = format!("{PRIVATE}-content\n").repeat(70_000);
    for (tool_name, input) in [
        (
            "Write",
            json!({"file_path": "/work/big.txt", "content": content}),
        ),
        (
            "MultiEdit",
            json!({"file_path": "/work/big.txt", "edits": [
                {"old_string": content, "new_string": content, "replace_all": false},
            ]}),
        ),
        (
            "Edit",
            json!({"file_path": "/work/big.txt", "old_string": content, "new_string": content}),
        ),
    ] {
        let payload = json!({
            "session_id": "s",
            "tool_name": tool_name,
            "tool_use_id": "toolu_1",
            "tool_input": input,
        });
        for hook in ["PreToolUse", "PostToolUse"] {
            let event = map_json(hook, &payload).unwrap();
            let line = encode_batch(&Batch::from(event.clone())).unwrap();
            assert!(
                line.len() < 4096,
                "{tool_name} {hook}: {} bytes",
                line.len()
            );
            assert_only_allowlisted(&event, tool_name);
        }
        let EventBody::ToolStarted(body) = map_json("PreToolUse", &payload).unwrap().body else {
            panic!("{tool_name}");
        };
        assert_eq!(body.summary.as_deref(), Some("/work/big.txt"));
    }
}

#[test]
fn carries_the_reporting_tool_and_its_parent() {
    let parent = SessionKey {
        source: Source::ClaudeCode,
        id: "dispatcher".into(),
    };
    let mut envelope = envelope();
    envelope.origin.tool = ReportingTool::ClaudeCodeBackgroundJob;
    envelope.origin.parent_session = Some(parent.clone());
    let payload = parse_payload(&mut br#"{"session_id": "s"}"#.to_vec()).unwrap();
    let event = to_event("Stop", payload, envelope).unwrap();
    assert_eq!(event.tool, ReportingTool::ClaudeCodeBackgroundJob);
    assert_eq!(event.parent_session, Some(parent));
}

const CHILD: &str = "local_00000000-0000-4000-8000-000000000002";

/// Desktop's response sentence for a started session.
fn started(title: &str, id: &str) -> String {
    format!(
        "Started session \"{title}\" (session_id: {id}, name: PRIVATE-name). It runs on its own."
    )
}

fn start_session_payload(tool_name: &str, response: &Value) -> Value {
    json!({
        "session_id": "s",
        "tool_name": tool_name,
        "tool_use_id": "toolu_1",
        "tool_input": {
            "title": "Fix login bug",
            "prompt": "PRIVATE prompt",
            "background": "PRIVATE background",
        },
        "tool_response": response,
    })
}

fn child_of(event: &SessionEvent) -> Option<&ChildSession> {
    match &event.body {
        EventBody::ToolFinished(body) => body.child_session.as_ref(),
        other => panic!("not tool.finished: {other:?}"),
    }
}

#[test]
fn a_start_tool_carries_the_session_it_started_and_nothing_else() {
    let text = started("Fix login bug", CHILD);
    for tool in desktop::START_SESSION_TOOLS {
        for response in [
            json!(text),
            json!([{"type": "text", "text": text}]),
            json!({"content": [{"type": "text", "text": text}]}),
        ] {
            let event = map_json("PostToolUse", &start_session_payload(tool, &response)).unwrap();
            assert_eq!(
                child_of(&event),
                Some(&ChildSession {
                    host_session_id: CHILD.to_owned(),
                    title: Some("Fix login bug".to_owned()),
                }),
                "{tool} {response}"
            );
            assert_only_allowlisted(&event, tool);
        }
    }
}

#[test]
fn no_child_session_without_a_successful_start_naming_one_id() {
    let named = json!([{"type": "text", "text": started("Fix login bug", CHILD)}]);
    let start = desktop::START_SESSION_TOOLS[0];
    // A failed call: its error text is never read, whatever it says.
    let mut failed = start_session_payload(start, &named);
    failed["error"] = json!(format!("PRIVATE session_id: {CHILD}"));
    let event = map_json("PostToolUseFailure", &failed).unwrap();
    assert_eq!(child_of(&event), None);
    // Another tool, even one whose output names an id.
    for tool in [
        "Bash",
        "mcp__ccd_session__dismiss_task",
        "mcp__other__start_session",
    ] {
        let event = map_json("PostToolUse", &start_session_payload(tool, &named)).unwrap();
        assert_eq!(child_of(&event), None, "{tool}");
    }
    // A start tool whose response names no started session, or two, or is an error.
    let other = "local_00000000-0000-4000-8000-000000000003";
    for response in [
        json!("The user chose to do it here."),
        json!(null),
        json!([{"type": "text", "text": format!(
            "Proposed \"Look at session_id: {CHILD}\" (task_id: task_00000001). PRIVATE"
        )}]),
        json!([{"type": "text", "text": format!("Session started.\nsession_id: {CHILD}")}]),
        json!([{"type": "text", "text": format!("parent_session_id: {CHILD}")}]),
        json!([
            {"type": "text", "text": started("a", CHILD)},
            {"type": "text", "text": started("b", other)},
        ]),
        json!({"isError": true, "content": [{"type": "text", "text": started("a", CHILD)}]}),
    ] {
        let event = map_json("PostToolUse", &start_session_payload(start, &response)).unwrap();
        assert_eq!(child_of(&event), None, "{response}");
    }
    // The call starting is not the session starting.
    let event = map_json("PreToolUse", &start_session_payload(start, &named)).unwrap();
    assert!(matches!(event.body, EventBody::ToolStarted(_)));
    assert_only_allowlisted(&event, "PreToolUse");
}

#[test]
fn a_started_session_title_is_optional_and_cut() {
    let start = desktop::START_SESSION_TOOLS[0];
    let response = json!(started("Fix login bug", CHILD));
    let mut payload = start_session_payload(start, &response);
    payload["tool_input"] = json!({"prompt": "PRIVATE"});
    let event = map_json("PostToolUse", &payload).unwrap();
    assert_eq!(child_of(&event).unwrap().title, None);

    payload["tool_input"] = json!({"title": "é".repeat(HOST_TITLE_CHARS + 50)});
    let event = map_json("PostToolUse", &payload).unwrap();
    let title = child_of(&event).unwrap().title.clone().unwrap();
    assert_eq!(title.chars().count(), HOST_TITLE_CHARS);
    assert!(title.ends_with(ELLIPSIS));
}

#[test]
fn every_event_carries_the_host_session() {
    let payload = json!({
        "session_id": "s",
        "tool_name": "Bash",
        "notification_type": "permission_prompt",
        "mcp_server_name": "server",
        "agent_id": "agent-1",
        "agent_type": "general-purpose",
    });
    for hook in MAPPED_HOOKS {
        let event = map_json(hook, &payload).unwrap();
        assert_eq!(
            event.host_session_id.as_deref(),
            Some("local_00000000-0000-4000-8000-000000000001"),
            "{hook}"
        );
        assert_eq!(
            event.host_title.as_deref(),
            Some("Fix flaky test"),
            "{hook}"
        );
    }
    // Payload fields of those names are not read: only the environment names the host session.
    let event = to_event(
        "Stop",
        parse_payload(
            &mut br#"{"session_id": "s", "host_session_id": "PRIVATE", "host_title": "PRIVATE"}"#
                .to_vec(),
        )
        .unwrap(),
        {
            let mut envelope = envelope();
            envelope.origin.host_session_id = None;
            envelope.origin.host_title = None;
            envelope
        },
    )
    .unwrap();
    assert_eq!(event.host_session_id, None);
    assert_eq!(event.host_title, None);
}

#[test]
fn a_crafted_title_never_links_another_session() {
    let other = "local_00000000-0000-4000-8000-000000000003";
    let title = format!("Look at session_id: {other}");
    let start = desktop::START_SESSION_TOOLS[0];
    let mut payload = start_session_payload(
        start,
        &json!([
            {"type": "text", "text": started(&title, CHILD)}
        ]),
    );
    payload["tool_input"]["title"] = json!(title);
    let event = map_json("PostToolUse", &payload).unwrap();
    let child = child_of(&event).unwrap();
    assert_eq!(
        child.host_session_id, CHILD,
        "the started session, not the one in the title"
    );
    assert_eq!(child.title.as_deref(), Some(title.as_str()));
}

#[test]
fn a_crafted_name_never_links_another_session() {
    let other = "local_00000000-0000-4000-8000-000000000003";
    let text = format!(
        "Started session \"Fix login bug\" (session_id: {CHILD}, name: x\" (session_id: {other})). \
         It runs on its own."
    );
    let start = desktop::START_SESSION_TOOLS[0];
    let event = map_json(
        "PostToolUse",
        &start_session_payload(start, &json!([{"type": "text", "text": text}])),
    )
    .unwrap();
    assert_eq!(child_of(&event).unwrap().host_session_id, CHILD);
}

#[test]
fn prompt_preview_skips_injected_blocks() {
    let preview = |prompt: &str| {
        let event = map_json(
            "UserPromptSubmit",
            &json!({"session_id": "s", "prompt": prompt}),
        )
        .unwrap();
        let EventBody::TurnStarted(body) = event.body else {
            panic!("{event:?}");
        };
        body.prompt_preview
    };
    assert_eq!(
        preview(
            "<system-reminder>\nThe user forked this session\n</system-reminder>\nFix login bug"
        )
        .as_deref(),
        Some("Fix login bug")
    );
    // Nothing but injected blocks: the turn still starts, without a preview.
    assert_eq!(preview("<system-reminder>status</system-reminder>"), None);
}

#[test]
fn reads_grok_camel_case_payloads() {
    // Grok Build's documented field names (PRD 04 FR-12: its runs are reported too).
    let event = map_json(
        "PreToolUse",
        &json!({
            "hookEventName": "PreToolUse",
            "sessionId": "grok-session",
            "cwd": "/work",
            "workspaceRoot": "/work",
            "toolName": "Bash",
            "toolInput": {"command": "ls -la\nPRIVATE"}
        }),
    )
    .unwrap();
    assert_eq!(event.session.id, "grok-session");
    let EventBody::ToolStarted(body) = event.body else {
        panic!("{:?}", event.body);
    };
    assert_eq!(body.tool_name, "Bash");
    let summary = body.summary.unwrap();
    assert!(summary.starts_with("ls -la"), "{summary}");
    assert!(!summary.contains("PRIVATE"), "{summary}");

    // Both forms: the event still goes out, and the snake_case form wins.
    let event = map_json(
        "PreToolUse",
        &json!({
            "session_id": "snake-session",
            "sessionId": "camel-session",
            "tool_name": "Read",
            "toolName": "Bash",
            "tool_input": {"file_path": "/work/a.txt"},
            "toolInput": {"command": "PRIVATE"}
        }),
    )
    .unwrap();
    assert_eq!(event.session.id, "snake-session");
    let EventBody::ToolStarted(body) = event.body else {
        panic!("{:?}", event.body);
    };
    assert_eq!(body.tool_name, "Read");
    assert_eq!(body.summary.as_deref(), Some("/work/a.txt"));

    // A camelCase field fills in only the snake_case one that is missing.
    let event = map_json(
        "PreToolUse",
        &json!({"session_id": "snake-session", "toolName": "Bash", "toolInput": {"command": "ls"}}),
    )
    .unwrap();
    assert_eq!(event.session.id, "snake-session");
    let EventBody::ToolStarted(body) = event.body else {
        panic!("{:?}", event.body);
    };
    assert_eq!(body.tool_name, "Bash");
}

// --- Waits on the user (HKH-3) ---

fn attention_of(event: &SessionEvent) -> &AttentionRequested {
    let EventBody::AttentionRequested(body) = &event.body else {
        panic!("not an attention: {event:?}");
    };
    body
}

#[test]
fn a_permission_request_carries_its_calls_digest_and_never_its_input() {
    let input = json!({"command": "touch a.txt\nPRIVATE-second-line", "description": "PRIVATE"});
    let payload = json!({
        "session_id": "s",
        "prompt_id": "p",
        "tool_name": "Bash",
        "tool_use_id": "toolu_1",
        "tool_input": input,
    });
    let started = map_json("PreToolUse", &payload).unwrap();
    let asked = map_json("PermissionRequest", &payload).unwrap();
    let EventBody::ToolStarted(started) = &started.body else {
        panic!("{started:?}");
    };
    let request = attention_of(&asked);
    assert_eq!(request.input_digest, started.input_digest);
    assert_eq!(request.prompt_id.as_deref(), Some("p"));
    // The hook names no call; the backend ties it by digest.
    assert_eq!(request.tool_use_id, None);
    let digest = request.input_digest.as_deref().unwrap();
    assert_eq!(digest.len(), nakama_schema::INPUT_DIGEST_HEX);
    assert!(
        digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert!(matches!(
        &request.request,
        AttentionRequest::Permission { tool_name: Some(tool), summary: Some(summary), message: None }
            if tool == "Bash" && summary == "touch a.txt …"
    ));
    assert_only_allowlisted(&asked, "PermissionRequest");

    // Another input, even one differing only in a field never forwarded, has another digest.
    let mut other = payload.clone();
    other["tool_input"]["description"] = json!("PRIVATE other");
    let other = map_json("PermissionRequest", &other).unwrap();
    assert_ne!(attention_of(&other).input_digest, request.input_digest);
}

#[test]
fn the_digest_is_of_the_input_text_as_sent() {
    // Byte-identical `tool_input` in both hooks (HKH-P1) gives one digest; the helper never
    // re-serializes it.
    let pre =
        br#"{"session_id": "s", "tool_name": "Bash", "tool_input": {"command": "ls",  "a": 1}}"#;
    let ask = br#"{"session_id": "s", "tool_name": "Bash", "tool_input": {"command": "ls",  "a": 1}, "permission_suggestions": []}"#;
    let EventBody::ToolStarted(started) = map("PreToolUse", pre).unwrap().body else {
        panic!("PreToolUse");
    };
    let asked = map("PermissionRequest", ask).unwrap();
    assert_eq!(attention_of(&asked).input_digest, started.input_digest);
    assert_eq!(
        started.input_digest.as_deref(),
        Some(crate::hook::payload::digest(br#"{"command": "ls",  "a": 1}"#).as_str())
    );
}

#[test]
fn ask_user_question_is_a_question_from_both_hooks() {
    let payload = json!({
        "session_id": "s",
        "prompt_id": "p",
        "tool_name": "AskUserQuestion",
        "tool_use_id": "toolu_q",
        "tool_input": {"questions": [
            {"question": "Which color?", "header": "Color", "multiSelect": true, "options": [
                {"label": "Red", "description": "Warm"},
                {"label": "Blue"},
                {"description": "no label"},
                "not an option",
            ]},
            {"question": "Second?", "options": [{"label": "Later"}]},
        ]},
    });
    let pre = map_json("PreToolUse", &payload).unwrap();
    let ask = map_json("PermissionRequest", &payload).unwrap();
    for (event, id) in [(&pre, Some("toolu_q")), (&ask, None)] {
        let body = attention_of(event);
        assert_eq!(body.tool_use_id.as_deref(), id);
        let AttentionRequest::Question {
            origin,
            question,
            options,
            multi_select,
        } = &body.request
        else {
            panic!("not a question: {event:?}");
        };
        assert_eq!(*origin, QuestionOrigin::AskUserQuestion);
        assert_eq!(question, "Which color?");
        assert!(*multi_select);
        let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Red", "Blue"]);
        assert_eq!(options[0].description.as_deref(), Some("Warm"));
    }
    assert_eq!(
        attention_of(&pre).input_digest,
        attention_of(&ask).input_digest
    );

    // Unreadable questions still ask, so the session still needs you.
    let unreadable =
        json!({"session_id": "s", "tool_name": "AskUserQuestion", "tool_input": {"questions": 7}});
    let body = attention_of(&map_json("PermissionRequest", &unreadable).unwrap()).clone();
    assert!(
        matches!(body.request, AttentionRequest::Question { ref question, .. } if question.is_empty())
    );
}

#[test]
fn only_a_permission_prompt_notification_is_a_reminder() {
    for (kind, mapped) in [
        ("permission_prompt", true),
        ("idle_prompt", false),
        ("auth_success", false),
        ("elicitation_response", false),
        ("agent_needs_input", false),
    ] {
        let payload = json!({
            "session_id": "s",
            "prompt_id": "p",
            "notification_type": kind,
            "message": "Claude needs your permission to use Bash",
        });
        let event = map_json("Notification", &payload);
        assert_eq!(event.is_some(), mapped, "{kind}");
        if let Some(event) = event {
            let body = attention_of(&event);
            assert!(body.reminder);
            assert_eq!(body.prompt_id.as_deref(), Some("p"));
        }
    }
}

#[test]
fn only_the_exact_held_message_text_is_a_held_message() {
    // Q86 (RPL-P2): a terminal holding a peer message reminds with exactly this message. Any
    // other text, a near miss included, stays a permission reminder.
    let notification = |message: &str| {
        let payload = json!({
            "session_id": "s",
            "prompt_id": "p",
            "notification_type": "permission_prompt",
            "message": message,
        });
        attention_of(&map_json("Notification", &payload).unwrap()).clone()
    };
    let held = notification("A message from another session needs your approval");
    assert!(!held.reminder);
    assert_eq!(held.prompt_id.as_deref(), Some("p"));
    assert_eq!(
        held.request,
        AttentionRequest::HeldMessage {
            message: Some("A message from another session needs your approval".to_owned()),
        }
    );
    for other in [
        "Claude needs your permission",
        "Claude needs your permission to use Bash",
        "A message from another session needs your approval.",
        "a message from another session needs your approval",
        " A message from another session needs your approval",
    ] {
        let body = notification(other);
        assert!(body.reminder, "{other}");
        assert!(
            matches!(body.request, AttentionRequest::Permission { .. }),
            "{other}"
        );
    }
}

#[test]
fn mcp_forms_wait_in_the_terminal_and_never_in_claude_desktop() {
    let form = json!({
        "session_id": "s",
        "prompt_id": "p",
        "mcp_server_name": "colors",
        "message": "Pick a color and a size.",
        "mode": "form",
        "requested_schema": {"type": "object", "properties": {
            "color": {"type": "string", "title": "Color", "enum": ["red", "blue"]},
            "size": {"type": "string", "enum": ["S", 7, "L"]},
            "note": {"type": "string", "title": "PRIVATE-free-text-title-is-fine-but-unused"},
            "odd": "PRIVATE",
        }},
    });
    let result = json!({
        "session_id": "s",
        "prompt_id": "p",
        "mcp_server_name": "colors",
        "action": "accept",
        "content": {"color": "PRIVATE-answer"},
    });
    let terminal = map_json("Elicitation", &form).unwrap();
    let body = attention_of(&terminal);
    assert_eq!(body.mcp_server.as_deref(), Some("colors"));
    let AttentionRequest::Question {
        origin,
        question,
        options,
        ..
    } = &body.request
    else {
        panic!("{terminal:?}");
    };
    assert_eq!(*origin, QuestionOrigin::McpElicitation);
    assert_eq!(question, "Pick a color and a size.");
    let options: Vec<_> = options
        .iter()
        .map(|o| (o.label.as_str(), o.description.as_deref()))
        .collect();
    assert_eq!(
        options,
        [
            ("red", Some("Color")),
            ("blue", Some("Color")),
            ("S", Some("size")),
            ("L", Some("size")),
        ]
    );
    let resolved = map_json("ElicitationResult", &result).unwrap();
    assert_eq!(
        resolved.body,
        EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: None,
            prompt_id: Some("p".to_owned()),
            mcp_server: Some("colors".to_owned()),
            no_reminder: false,
        })
    );
    assert_only_allowlisted(&resolved, "ElicitationResult");

    // Claude Desktop declines every form itself (Q47): neither hook sends anything.
    for (hook, payload) in [("Elicitation", &form), ("ElicitationResult", &result)] {
        let mut desktop = envelope();
        desktop.entrypoint = Some(desktop::DESKTOP_ENTRYPOINT.to_owned());
        let mut bytes = payload.to_string().into_bytes();
        assert!(
            to_event(hook, parse_payload(&mut bytes).unwrap(), desktop).is_none(),
            "{hook}"
        );
    }
}

#[test]
fn a_compaction_is_no_sub_agent() {
    // Every compaction fires `SubagentStop` with a blank type and no `SubagentStart` (HKH-P1b).
    for hook in ["SubagentStart", "SubagentStop"] {
        for agent_type in [json!(""), json!("  "), json!(null)] {
            let payload = json!({"session_id": "s", "agent_id": "a1", "agent_type": agent_type});
            assert!(map_json(hook, &payload).is_none(), "{hook} {agent_type}");
        }
        let payload = json!({"session_id": "s", "agent_type": "general-purpose"});
        assert!(map_json(hook, &payload).is_none(), "{hook} without an id");
    }
    let payload = json!({"session_id": "s", "agent_id": "a1", "agent_type": "general-purpose"});
    let EventBody::SessionUpdated(body) = map_json("SubagentStop", &payload).unwrap().body else {
        panic!("SubagentStop");
    };
    assert_eq!(
        body.subagent,
        Some(SubagentActivity {
            agent_id: "a1".to_owned(),
            agent_type: Some("general-purpose".to_owned()),
            state: SubagentState::Stopped,
        })
    );
}

#[test]
fn a_sub_agent_start_is_reported() {
    let payload = json!({"session_id": "s", "agent_id": "a1", "agent_type": "Explore"});
    let EventBody::SessionUpdated(body) = map_json("SubagentStart", &payload).unwrap().body else {
        panic!("SubagentStart");
    };
    assert_eq!(
        body.subagent,
        Some(SubagentActivity {
            agent_id: "a1".to_owned(),
            agent_type: Some("Explore".to_owned()),
            state: SubagentState::Started,
        })
    );
}

/// The background sub-agents a `Stop` with `background_tasks` reports.
fn background(tasks: &Value) -> Option<Vec<(String, Option<String>)>> {
    let payload = json!({"session_id": "s", "background_tasks": tasks});
    let EventBody::TurnFinished(body) = map_json("Stop", &payload).unwrap().body else {
        panic!("Stop");
    };
    body.background_subagents.map(|agents| {
        agents
            .into_iter()
            .map(|agent| (agent.agent_id, agent.agent_type))
            .collect()
    })
}

#[test]
fn stop_reports_the_sub_agents_still_running() {
    let sub = |id: &str| (id.to_owned(), Some("general-purpose".to_owned()));
    assert_eq!(background(&json!([])), Some(Vec::new()));
    assert_eq!(
        background(&json!([
            {"id": "a1", "type": "subagent", "status": "running", "agent_type": "general-purpose"},
            {"id": "b1", "type": "shell", "status": "running", "command": "PRIVATE"},
            {"id": "a2", "type": "subagent", "status": "completed", "agent_type": "Explore"},
            {"id": "a1", "type": "subagent", "status": "running", "agent_type": "general-purpose"},
            {"type": "subagent", "status": "running"},
            {"id": "a3", "type": "subagent", "agent_type": "general-purpose"},
            "PRIVATE",
        ])),
        Some(vec![sub("a1"), sub("a3")]),
        "shells, finished tasks, repeats and tasks without an id are skipped"
    );
    // Absent, or not a list: nothing can be told, so nothing is said.
    assert_eq!(background(&Value::Null), None);
    assert_eq!(background(&json!({"id": "a1"})), None);
    let payload = json!({"session_id": "s"});
    let EventBody::TurnFinished(body) = map_json("Stop", &payload).unwrap().body else {
        panic!("Stop");
    };
    assert_eq!(body.background_subagents, None);
}

#[test]
fn sub_agent_calls_carry_their_agent() {
    let payload = json!({
        "session_id": "s",
        "prompt_id": "p",
        "agent_id": "a1",
        "agent_type": "general-purpose",
        "tool_name": "Bash",
        "tool_use_id": "toolu_1",
        "tool_input": {"command": "ls"},
    });
    for hook in [
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionRequest",
    ] {
        let event = map_json(hook, &payload).unwrap();
        let body = serde_json::to_value(&event.body).unwrap();
        assert_eq!(body["agent_id"], "a1", "{hook}");
    }
}

// --- Claude Desktop's turn tools and title (HKH-4) ---

fn in_desktop(hook: &str, payload: &Value) -> Option<SessionEvent> {
    let mut envelope = envelope();
    envelope.entrypoint = Some(desktop::DESKTOP_ENTRYPOINT.to_owned());
    to_event(
        hook,
        parse_payload(&mut payload.to_string().into_bytes()).unwrap(),
        envelope,
    )
}

#[test]
fn a_wrap_up_that_asks_ends_the_turn_with_its_question() {
    let payload = json!({
        "session_id": "s",
        "prompt_id": "p",
        "tool_name": desktop::WRAP_UP,
        "tool_use_id": "toolu_w",
        "tool_input": {
            "recap": "PRIVATE recap",
            "ask": "Merge it?",
            "actions": [
                {"label": "Yes, merge"},
                {"action": "commit"},
                {"label": "Commit", "action": "commit"},
                {"label": "Not now", "action": "PRIVATE"},
                7,
            ],
            "blocked": true,
        },
    });
    let event = in_desktop("PreToolUse", &payload).unwrap();
    assert_only_allowlisted(&event, "wrap_up");
    let body = attention_of(&event);
    assert_eq!(body.tool_use_id.as_deref(), Some("toolu_w"));
    let AttentionRequest::Question {
        origin,
        question,
        options,
        ..
    } = &body.request
    else {
        panic!("{event:?}");
    };
    assert_eq!(*origin, QuestionOrigin::EndOfTurn);
    assert_eq!(question, "Merge it?");
    // `commit` and any other app action is Desktop's own button, not an answer.
    let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Yes, merge"]);

    // A recap alone, or a blank ask, is an ordinary call.
    for input in [
        json!({"recap": "PRIVATE recap"}),
        json!({"recap": "PRIVATE recap", "ask": "  ", "actions": [{"label": "x"}]}),
        json!({"recap": "PRIVATE recap", "ask": 7}),
    ] {
        let mut payload = payload.clone();
        payload["tool_input"] = input;
        let event = in_desktop("PreToolUse", &payload).unwrap();
        assert_eq!(event.body.kind(), "tool.started", "{payload}");
        assert_only_allowlisted(&event, "wrap_up recap");
    }
}

#[test]
fn update_plan_sends_the_plan_or_its_change() {
    let call = |input: Value| {
        let payload = json!({
            "session_id": "s",
            "tool_name": desktop::UPDATE_PLAN,
            "tool_use_id": "toolu_p",
            "tool_input": input,
        });
        in_desktop("PreToolUse", &payload).unwrap()
    };
    let plan = call(json!({"scope": "first_task", "items": [
        {"content": "Read the code", "status": "completed"},
        {"content": "Write it", "status": "in_progress"},
        {"content": "No status"},
        {"content": "Odd", "status": "blocked"},
        {"status": "pending"},
        {"content": "Test it", "status": "pending"},
    ]}));
    let EventBody::SessionUpdated(body) = &plan.body else {
        panic!("{plan:?}");
    };
    let steps = &body.plan.as_ref().unwrap().steps;
    let contents: Vec<_> = steps.iter().map(|step| step.content.as_str()).collect();
    assert_eq!(contents, ["Read the code", "Write it", "Test it"]);
    assert_eq!(body.plan.as_ref().unwrap().progress(), (1, 3));

    for (input, change) in [
        (
            json!({"advance": true}),
            PlanChange {
                advance: true,
                ..PlanChange::default()
            },
        ),
        (
            json!({"done": [2, "x", -1], "start": 4}),
            PlanChange {
                done: vec![2],
                start: Some(4),
                ..PlanChange::default()
            },
        ),
    ] {
        let event = call(input);
        assert_only_allowlisted(&event, "update_plan");
        let EventBody::SessionUpdated(body) = event.body else {
            panic!("update_plan");
        };
        assert_eq!(body.plan_change, Some(change));
    }

    // Nothing to show: an ordinary call.
    for input in [
        json!({}),
        json!({"advance": false, "done": []}),
        json!({"items": 7}),
    ] {
        assert_eq!(call(input).body.kind(), "tool.started");
    }
}

#[test]
fn todo_write_sends_the_todo_list_as_the_plan() {
    let call = |input: Value, agent_id: Option<&str>| {
        let mut payload = json!({
            "session_id": "s",
            "tool_name": "TodoWrite",
            "tool_use_id": "toolu_t",
            "tool_input": input,
        });
        if let Some(agent_id) = agent_id {
            payload["agent_id"] = json!(agent_id);
        }
        map_json("PreToolUse", &payload).unwrap()
    };
    let event = call(
        json!({"todos": [
            {"content": "Read the code", "status": "completed", "activeForm": "Reading the code"},
            {"content": "Write it", "status": "in_progress", "activeForm": "Writing it"},
            {"content": "Odd", "status": "blocked"},
            {"status": "pending"},
            {"content": "Test it", "status": "pending", "id": "3"},
        ]}),
        None,
    );
    assert_only_allowlisted(&event, "TodoWrite");
    let EventBody::SessionUpdated(body) = &event.body else {
        panic!("{event:?}");
    };
    let plan = body.plan.as_ref().unwrap();
    let steps: Vec<_> = plan
        .steps
        .iter()
        .map(|step| (step.content.as_str(), step.status))
        .collect();
    assert_eq!(
        steps,
        [
            ("Read the code", PlanStepStatus::Completed),
            ("Write it", PlanStepStatus::InProgress),
            ("Test it", PlanStepStatus::Pending),
        ]
    );
    // An emptied list clears the plan's steps.
    let EventBody::SessionUpdated(body) = call(json!({"todos": []}), None).body else {
        panic!("an empty list");
    };
    assert_eq!(body.plan.unwrap().steps, []);

    // A sub-agent's own list, and a call with no list: ordinary tool calls.
    let list = json!({"todos": [{"content": "Its own", "status": "pending"}]});
    assert_eq!(call(list, Some("agent-1")).body.kind(), "tool.started");
    for input in [json!({}), json!({"todos": 7})] {
        assert_eq!(call(input, None).body.kind(), "tool.started");
    }
}

#[test]
fn desktops_placeholder_title_is_no_title() {
    for (hook, payload) in [
        (
            "UserPromptSubmit",
            json!({"session_id": "s", "prompt": "hi", "session_title": "New session"}),
        ),
        (
            "SessionStart",
            json!({"session_id": "s", "source": "resume", "session_title": "New session"}),
        ),
    ] {
        let body = serde_json::to_value(in_desktop(hook, &payload).unwrap().body).unwrap();
        assert!(body.get("title").is_none(), "{hook}");
        // A terminal session someone named "New session" keeps it.
        let body = serde_json::to_value(map_json(hook, &payload).unwrap().body).unwrap();
        assert_eq!(body["title"], "New session", "{hook}");
        // Desktop's generated title is kept.
        let mut titled = payload.clone();
        titled["session_title"] = json!("Fix the login bug");
        let body = serde_json::to_value(in_desktop(hook, &titled).unwrap().body).unwrap();
        assert_eq!(body["title"], "Fix the login bug", "{hook}");
    }
}

#[test]
fn a_task_notification_prompt_is_marked_and_has_no_preview() {
    // Claude Code's own prompt reporting a finished background sub-agent (HKH-P1b, Q48).
    let payload = json!({
        "session_id": "s",
        "prompt": "  <task-notification>\nPRIVATE result\n</task-notification>",
    });
    let EventBody::TurnStarted(body) = map_json("UserPromptSubmit", &payload).unwrap().body else {
        panic!("UserPromptSubmit");
    };
    assert!(body.task_notification);
    assert_eq!(body.prompt_preview, None);

    for prompt in ["Fix the <task-notification> parser", "hello"] {
        let payload = json!({"session_id": "s", "prompt": prompt});
        let EventBody::TurnStarted(body) = map_json("UserPromptSubmit", &payload).unwrap().body
        else {
            panic!("UserPromptSubmit");
        };
        assert!(!body.task_notification, "{prompt}");
        assert_eq!(body.prompt_preview.as_deref(), Some(prompt));
    }
}
