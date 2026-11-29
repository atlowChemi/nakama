//! From a hook payload to a schema event: the hook mapping table (PRD 04, "Hook mapping").
//!
//! | Hook                       | Event             | Body fields                                               |
//! | -------------------------- | ----------------- | --------------------------------------------------------- |
//! | `SessionStart`             | `session.started` | title, transcript path, permission mode, effort           |
//! | `SessionStart` (`compact`) | `session.updated` | the same facts, without ending the turn                   |
//! | `UserPromptSubmit`         | `turn.started`    | prompt id, prompt preview, title, permission mode, effort |
//! | `PreToolUse`               | `tool.started`    | tool call id, tool name, one-line summary ([`summary`])   |
//! | `PostToolUse`              | `tool.finished`   | tool call id, tool name, `succeeded`                      |
//! | `PostToolUseFailure`       | `tool.finished`   | tool call id, tool name, `failed`                         |
//! | `Stop`                     | `turn.finished`   | last message preview                                      |
//! | `StopFailure`              | `turn.failed`     | error type                                                |
//! | `SessionEnd`               | `session.ended`   | reason                                                    |
//!
//! `SessionStart` also fires when Claude Code compacts the conversation (`source: "compact"`),
//! which can happen in the middle of a turn. The backend treats `session.started` as ending any
//! turn, so a compaction sends only the session's facts, as `session.updated`. HKH-P1 confirms
//! when it fires.
//!
//! Every event also carries the session id, working directory, project folder
//! (`CLAUDE_PROJECT_DIR`), agent PID, inbox socket and the tool that ran the hook. Other hooks send nothing until a later task maps them (attention in
//! HKH-3, Desktop enrichment in HKH-4, lifecycle hooks in HKH-6). Which payload fields are read
//! at all is decided in [`HookPayload`].

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded, SessionEvent, SessionKey,
    SessionStarted, SessionUpdated, Source, Timestamp, ToolFinished, ToolOutcome, ToolStarted,
    TurnFailed, TurnFinished, TurnStarted,
};

use super::payload::HookPayload;
use super::summary::summary;

/// Envelope fields that come from the helper's own process, not from the payload.
#[derive(Debug)]
pub struct Envelope {
    /// The new event's id.
    pub id: String,
    /// When the helper saw the hook.
    pub timestamp: Timestamp,
    /// The agent's PID: the helper's parent (PRD 04 FR-5).
    pub pid: u32,
    /// The session's project folder, from `CLAUDE_PROJECT_DIR` (PRD 04 FR-5a).
    pub project_dir: Option<String>,
    /// The session's inbox socket path (PRD 04 FR-6).
    pub inbox_socket: Option<String>,
    /// The tool that ran the hook (spec question Q28).
    pub tool: ReportingTool,
}

/// Maps one hook payload to the event to send, or `None` to send nothing.
///
/// Nothing is sent for a hook this table does not map, a payload without a `session_id` (the
/// event could not be tied to a session), or a tool hook without a `tool_name`.
pub fn to_event(hook_name: &str, payload: HookPayload, envelope: Envelope) -> Option<SessionEvent> {
    let HookPayload {
        session_id,
        cwd,
        transcript_path,
        permission_mode,
        effort,
        source,
        session_title,
        prompt_id,
        prompt_preview,
        tool_name,
        tool_use_id,
        tool_input,
        last_message_preview,
        error,
        reason,
    } = payload;
    let session_id = session_id?;
    let body = match hook_name {
        "SessionStart" if source.as_deref() == Some("compact") => {
            EventBody::SessionUpdated(SessionUpdated {
                title: session_title,
                transcript_path,
                permission_mode,
                effort,
                ..SessionUpdated::default()
            })
        }
        "SessionStart" => EventBody::SessionStarted(SessionStarted {
            title: session_title,
            transcript_path,
            permission_mode,
            effort,
        }),
        "UserPromptSubmit" => EventBody::TurnStarted(TurnStarted {
            prompt_id,
            prompt_preview,
            title: session_title,
            permission_mode,
            effort,
        }),
        "PreToolUse" => {
            let tool_name = tool_name?;
            EventBody::ToolStarted(ToolStarted {
                summary: summary(&tool_name, tool_input),
                tool_use_id,
                tool_name,
            })
        }
        "PostToolUse" | "PostToolUseFailure" => EventBody::ToolFinished(ToolFinished {
            tool_use_id,
            tool_name: tool_name?,
            outcome: if hook_name == "PostToolUse" {
                ToolOutcome::Succeeded
            } else {
                ToolOutcome::Failed
            },
        }),
        "Stop" => EventBody::TurnFinished(TurnFinished {
            last_message_preview,
        }),
        "StopFailure" => EventBody::TurnFailed(TurnFailed { error }),
        "SessionEnd" => EventBody::SessionEnded(SessionEnded { reason }),
        _ => return None,
    };
    Some(SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: envelope.id,
        timestamp: envelope.timestamp,
        session: SessionKey {
            source: Source::ClaudeCode,
            id: session_id,
        },
        tool: envelope.tool,
        pid: Some(envelope.pid),
        cwd,
        project_dir: envelope.project_dir,
        parent_session: None,
        inbox_socket: envelope.inbox_socket,
        body,
    })
}

#[cfg(test)]
mod tests;
