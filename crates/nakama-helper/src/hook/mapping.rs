//! From a hook payload to a schema event: the hook mapping table (PRD 04, "Hook mapping").
//!
//! | Hook                       | Event             | Body fields                                               |
//! | -------------------------- | ----------------- | --------------------------------------------------------- |
//! | `SessionStart`             | `session.started` | title, source, transcript path, permission mode, effort   |
//! | `SessionStart` (`compact`) | `session.updated` | the same facts, without ending the turn                   |
//! | `UserPromptSubmit`         | `turn.started`    | prompt id, prompt preview, title, permission mode, effort |
//! | `PreToolUse`               | `tool.started`    | tool call id, tool name, one-line summary ([`summary`])   |
//! | `PostToolUse`              | `tool.finished`   | tool call id, tool name, `succeeded`, started session     |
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
//! A `PostToolUse` of one of Desktop's start tools ([`desktop::START_SESSION_TOOLS`]) also carries
//! the session it started: the one Desktop session id its response names and the title from its
//! input. A failed call (`PostToolUseFailure`), a response naming no id or several, and every
//! other tool carry none.
//!
//! Every event also carries the session id, working directory, agent PID, and what
//! [`super::guards`] decided from the environment: the tool that ran the hook, the project
//! folder, host session id and title (Desktop's, [`desktop`]), the session that started it and
//! the inbox socket. Other hooks send nothing until a later task maps them (attention in
//! HKH-3, Desktop enrichment in HKH-4, lifecycle hooks in HKH-6). Which payload fields are read
//! at all is decided in [`HookPayload`].

use nakama_schema::{
    ChildSession, EventBody, SCHEMA_VERSION, SessionEnded, SessionEvent, SessionKey,
    SessionStarted, SessionUpdated, Source, Timestamp, ToolFinished, ToolOutcome, ToolStarted,
    TurnFailed, TurnFinished, TurnStarted,
};

use super::desktop::{self, SessionIds};
use super::guards::Origin;
use super::lenient;
use super::payload::HookPayload;
use super::summary::summary;

/// Envelope fields that come from the helper's own process, not from the payload.
#[derive(Debug)]
pub struct Envelope {
    /// The new event's id.
    pub id: String,
    /// When the helper saw the hook.
    pub timestamp: Timestamp,
    /// The tool that ran the hook, the agent's PID (PRD 04 FR-5) and the environment it
    /// forwards: project folder
    /// (`CLAUDE_PROJECT_DIR`, PRD 04 FR-5a), host session id and title ([`desktop`]), the
    /// session that started it, and the inbox socket when it is the agent's (FR-6, FR-14).
    /// Decided in [`super::guards`] (spec question Q28).
    pub origin: Origin,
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
        tool_response,
        last_message_preview,
        error,
        reason,
        // Already moved into the `snake_case` fields ([`HookPayload::with_camel_case`]).
        camel_session_id: _,
        camel_tool_name: _,
        camel_tool_input: _,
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
            source,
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
        "PostToolUse" | "PostToolUseFailure" => {
            let tool_name = tool_name?;
            let succeeded = hook_name == "PostToolUse";
            let child_session = (succeeded && desktop::starts_session(&tool_name))
                .then(|| {
                    child_session(
                        tool_input.and_then(|input| input.title).as_deref(),
                        &tool_response,
                    )
                })
                .flatten();
            EventBody::ToolFinished(ToolFinished {
                tool_use_id,
                tool_name,
                outcome: if succeeded {
                    ToolOutcome::Succeeded
                } else {
                    ToolOutcome::Failed
                },
                child_session,
            })
        }
        "Stop" => EventBody::TurnFinished(TurnFinished {
            last_message_preview,
        }),
        "StopFailure" => EventBody::TurnFailed(TurnFailed { error }),
        "SessionEnd" => EventBody::SessionEnded(SessionEnded { reason }),
        _ => return None,
    };
    Some(event(envelope, session_id, cwd, body))
}

/// The event to send: `body` in an envelope with the helper's own fields and the payload's
/// session id and working directory.
fn event(
    envelope: Envelope,
    session_id: String,
    cwd: Option<String>,
    body: EventBody,
) -> SessionEvent {
    let Envelope {
        id,
        timestamp,
        origin:
            Origin {
                tool,
                pid,
                project_dir,
                host_session_id,
                host_title,
                parent_session,
                inbox_socket,
            },
    } = envelope;
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id,
        timestamp,
        session: SessionKey {
            source: Source::ClaudeCode,
            id: session_id,
        },
        tool,
        pid: Some(pid),
        cwd,
        project_dir,
        host_session_id,
        host_title,
        parent_session,
        inbox_socket,
        body,
    }
}

/// The session a Desktop start tool started: the id its response names, read with the call's
/// full `title`, and that title cut like a host title.
fn child_session(title: Option<&str>, response: &SessionIds) -> Option<ChildSession> {
    let host_session_id = response.single(title)?;
    Some(ChildSession {
        host_session_id,
        title: title.and_then(lenient::cap_host_title),
    })
}

#[cfg(test)]
mod tests;
