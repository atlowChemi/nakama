//! Transcript tests (PRD 08 AC-1, AC-2, AC-3's parse time, AC-6). Fixtures are sanitized CLI and
//! Desktop transcripts built from probe CNV-P1's sample lines (`fixtures/`), and the probe's own
//! samples (`docs/probes/fixtures/cnv-p1/`). Files are written in temporary directories only.

mod fixtures;
mod images;
mod perf;
mod store;
mod stream;
mod tail;

use super::{Item, ItemBody, Parser, TranscriptKind};

const CLI: &str = include_str!("fixtures/cli-conversation.jsonl");
const DESKTOP: &str = include_str!("fixtures/desktop-conversation.jsonl");
const DESKTOP_SUBAGENT: &str = include_str!("fixtures/desktop-subagent.jsonl");

/// Every line of `text`, read by a parser of `kind`.
fn parse(text: &str, kind: TranscriptKind) -> Parser {
    let mut parser = Parser::new(kind);
    parser.push_all(text.as_bytes());
    parser
}

/// The item's kind, as serialized.
fn kind(item: &Item) -> &'static str {
    match &item.body {
        ItemBody::Prompt(_) => "prompt",
        ItemBody::PeerMessage(_) => "peer_message",
        ItemBody::TaskResult(_) => "task_result",
        ItemBody::Text(_) => "text",
        ItemBody::Thinking(_) => "thinking",
        ItemBody::ToolCall(_) => "tool_call",
        ItemBody::Question(_) => "question",
        ItemBody::PlanUpdate(_) => "plan_update",
        ItemBody::Recap(_) => "recap",
        ItemBody::Interrupt => "interrupt",
        ItemBody::Compaction(_) => "compaction",
        ItemBody::SlashCommand(_) => "slash_command",
        ItemBody::ShellCommand(_) => "shell_command",
        ItemBody::Notice(_) => "notice",
    }
}

/// A transcript line for the tail and stream tests: a human prompt.
fn prompt_line(uuid: &str, text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:00.000Z",
        "sessionId": "s1",
        "message": {"role": "user", "content": text},
        "origin": {"kind": "human"},
    })
    .to_string()
}

/// A transcript line: a tool call.
fn tool_use_line(uuid: &str, tool_use_id: &str) -> String {
    serde_json::json!({
        "type": "assistant",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:01.000Z",
        "message": {
            "id": format!("msg-{uuid}"),
            "model": "claude-opus-5-5",
            "content": [{"type": "tool_use", "id": tool_use_id, "name": "Bash",
                         "input": {"command": "true"}}],
            "usage": {"input_tokens": 3, "output_tokens": 5},
        },
    })
    .to_string()
}

/// A transcript line: a tool call's result.
fn tool_result_line(uuid: &str, tool_use_id: &str) -> String {
    serde_json::json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:03.500Z",
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": tool_use_id, "content": "ok"}
        ]},
        "permissionDecision": {"decision": "accept", "source": "config"},
    })
    .to_string()
}
