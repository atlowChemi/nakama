//! From a hook payload to a schema event: the hook mapping table (PRD 04, "Hook mapping").
//!
//! | Hook                       | Event             | Body fields                                               |
//! | -------------------------- | ----------------- | --------------------------------------------------------- |
//! | `SessionStart`             | `session.started` | title, source, transcript path, permission mode, effort   |
//! | `SessionStart` (`compact`) | `session.updated` | the same facts, without ending the turn                   |
//! | `UserPromptSubmit`         | `turn.started`    | prompt id, prompt preview, title, permission mode, effort |
//! | `PreToolUse`               | `tool.started`    | tool call id, tool name, one-line summary ([`summary`])   |
//! | `PostToolUse`              | `tool.finished`   | tool call id, tool name, `succeeded`, started session or background sub-agent |
//! | `PostToolUseFailure`       | `tool.finished`   | tool call id, tool name, `failed`                         |
//! | `Stop`                     | `turn.finished`   | last message preview, sub-agents running in the background |
//! | `StopFailure`              | `turn.failed`     | error type                                                |
//! | `SessionEnd`               | `session.ended`   | reason                                                    |
//! | `SubagentStart`            | `session.updated` | the sub-agent that started, with its type (HKH-6)         |
//! | `SubagentStop`             | `session.updated` | the sub-agent that stopped, which also closes its waits   |
//!
//! Waits on the user ([`attention`], HKH-3):
//!
//! | Hook                                     | Event                 | Body fields                                  |
//! | ---------------------------------------- | --------------------- | -------------------------------------------- |
//! | `PreToolUse` for `AskUserQuestion`       | `attention.requested` | question with options, tool call id          |
//! | `PermissionRequest`                      | `attention.requested` | permission: tool name, one-line summary      |
//! | `PermissionRequest` for `AskUserQuestion`| `attention.requested` | the same question, without the call id       |
//! | `Notification` (`permission_prompt`)    | `attention.requested` | a reminder: Claude Code's message            |
//! | the same, held peer message (Q86)        | `attention.requested` | held message: a wait of its own, no reminder |
//! | `Elicitation` (not in Claude Desktop)    | `attention.requested` | question: the MCP server's message, choices  |
//! | `ElicitationResult` (not in Desktop)     | `attention.resolved`  | the MCP server                               |
//!
//! Claude Desktop's turn tools ([`desktop`], HKH-4):
//!
//! | Hook                                      | Event                 | Body fields                         |
//! | ----------------------------------------- | --------------------- | ----------------------------------- |
//! | `PreToolUse` for `wrap_up` with an `ask`  | `attention.requested` | end-of-turn question, its buttons   |
//! | `PreToolUse` for `update_plan`            | `session.updated`     | the plan, or a change to its progress |
//!
//! Claude Code's `TodoWrite` ([`todos`]): its `PreToolUse` from the main agent sends the todo list
//! as the session's plan (`session.updated`), as `update_plan` does.
//!
//! Tool events and requests also carry the prompt id, the sub-agent id (inside a sub-agent) and,
//! for `PreToolUse` and `PermissionRequest`, a digest of the call's input ([`HookPayload`]).
//! `PermissionRequest` cannot name its call, so the backend ties it to the `tool.started` with the
//! same prompt, sub-agent, tool and digest (spec question Q4). Claude Desktop answers MCP forms
//! itself, declining each about 20 ms after it opens with nobody asked (spec question Q47), so
//! its `Elicitation` and `ElicitationResult` send nothing. Other `Notification` types, and
//! `PostToolBatch`, `PreCompact` and `PostCompact`, send nothing.
//!
//! `SessionStart` also fires when Claude Code compacts the conversation (`source: "compact"`),
//! which can happen in the middle of a turn. The backend treats `session.started` as ending any
//! turn, so a compaction sends only the session's facts, as `session.updated`. A compaction never
//! changes turn state (HKH-P1b): a manual `/compact` fires no `UserPromptSubmit` and no `Stop`, and
//! an automatic one runs inside a turn that goes on, so `PreCompact` and `PostCompact` stay
//! unmapped. Every compaction also fires a `SubagentStop` with a blank `agent_type`, which is no
//! sub-agent and sends nothing.
//!
//! A sub-agent started in the background outlives its turn: `Stop` lists it in `background_tasks`
//! (`type: "subagent"`), and only its `SubagentStop` ends it. `turn.finished` carries the
//! sub-agents still running, so one whose `SubagentStop` was lost ends at the next `Stop` that no
//! longer lists it (spec question Q48). Background shells, and a task's description and command,
//! are never read.
//!
//! A `PostToolUse` of one of Desktop's start tools ([`desktop::START_SESSION_TOOLS`]) also carries
//! the session it started: the one Desktop session id its response names and the title from its
//! input. A failed call (`PostToolUseFailure`), a response naming no id or several, and every
//! other tool carry none.
//!
//! Every event also carries the session id, working directory, agent PID, and what
//! [`super::guards`] decided from the environment: the tool that ran the hook, the project
//! folder, host session id and title (Desktop's, [`desktop`]), the session that started it and
//! the inbox socket. Other hooks send nothing. Desktop's placeholder title "New session" reads as no title ([`desktop`]). Which payload fields are read at all is decided in
//! [`HookPayload`].

use nakama_schema::{
    BackgroundSubagent, ChildSession, EventBody, ReportingTool, SCHEMA_VERSION, SessionEnded,
    SessionEvent, SessionKey, SessionStarted, SessionUpdated, Source, SubagentActivity,
    SubagentState, Timestamp, ToolFinished, ToolOutcome, ToolStarted, TurnFailed, TurnFinished,
    TurnStarted,
};

use super::attention;
use super::desktop::{self, SessionIds};
use super::folders::folders;
use super::guards::Origin;
use super::lenient;
use super::payload::{BackgroundTask, HookPayload, ToolInput};
use super::summary::summary;
use super::todos;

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
    /// How the agent was started (`CLAUDE_CODE_ENTRYPOINT`): `claude-desktop` for Claude
    /// Desktop's own Claude Code ([`desktop::DESKTOP_ENTRYPOINT`]).
    pub entrypoint: Option<String>,
}

impl Envelope {
    /// Whether Claude Desktop's own Claude Code ran the hook.
    fn in_desktop(&self) -> bool {
        self.origin.tool == ReportingTool::ClaudeCode
            && self.entrypoint.as_deref() == Some(desktop::DESKTOP_ENTRYPOINT)
    }
}

/// Maps one hook payload to the event to send, or `None` to send nothing.
///
/// Nothing is sent for a hook this table does not map, a payload without a `session_id` (the
/// event could not be tied to a session), or a tool hook without a `tool_name`.
pub fn to_event(
    hook_name: &str,
    mut payload: HookPayload,
    envelope: Envelope,
) -> Option<SessionEvent> {
    let session_id = payload.session_id.take()?;
    let cwd = payload.cwd.take();
    let body = match hook_name {
        "PermissionRequest" | "Notification" | "Elicitation" | "ElicitationResult" => {
            attention::body(hook_name, payload, envelope.in_desktop())?
        }
        // The question is the wait; the call is named, so a `PermissionRequest` for it joins
        // this attention instead of adding one (HKH-P1b).
        "PreToolUse" if attention::asks_user(&payload) => {
            attention::body(hook_name, payload, envelope.in_desktop())?
        }
        // Desktop's turn tools: a question that ends the turn, and the plan (HKH-4).
        "PreToolUse" if desktop::enriches(&payload) => desktop::body(payload)?,
        // Claude Code's own todo list, as the plan (PRD 04 FR-9).
        "PreToolUse" if todos::enriches(&payload) => todos::body(payload)?,
        _ => body(hook_name, payload, envelope.in_desktop())?,
    };
    Some(event(envelope, session_id, cwd, body))
}

/// The body of a lifecycle or tool hook's event ([`attention::body`] maps the waits).
fn body(hook_name: &str, payload: HookPayload, in_desktop: bool) -> Option<EventBody> {
    let HookPayload {
        transcript_path,
        permission_mode,
        effort,
        source,
        session_title,
        prompt_id,
        prompt,
        tool_name,
        tool_use_id,
        tool_input,
        tool_response,
        agent_id,
        agent_type,
        last_message_preview,
        background_tasks,
        error,
        reason,
        // Taken by [`to_event`].
        session_id: _,
        cwd: _,
        // Read for the waits only ([`attention::body`]).
        notification_type: _,
        message: _,
        mcp_server_name: _,
        requested_schema: _,
        // Already moved into the `snake_case` fields ([`HookPayload::with_camel_case`]).
        camel_session_id: _,
        camel_tool_name: _,
        camel_tool_input: _,
    } = payload;
    let session_title = desktop::session_title(session_title, in_desktop);
    Some(match hook_name {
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
        "UserPromptSubmit" => {
            let prompt = prompt.unwrap_or_default();
            EventBody::TurnStarted(TurnStarted {
                prompt_id,
                prompt_preview: prompt.preview,
                title: session_title,
                permission_mode,
                effort,
                task_notification: prompt.task_notification,
            })
        }
        "PreToolUse" => {
            let tool_name = tool_name?;
            let input_digest = tool_input.as_ref().and_then(|input| input.digest.clone());
            let folders = folders(&tool_name, tool_input.as_ref());
            EventBody::ToolStarted(ToolStarted {
                summary: summary(&tool_name, tool_input),
                tool_use_id,
                tool_name,
                prompt_id,
                agent_id,
                input_digest,
                folders,
            })
        }
        "PostToolUse" | "PostToolUseFailure" => {
            let succeeded = hook_name == "PostToolUse";
            let child_session =
                child_session(succeeded, tool_name.as_deref()?, tool_input, &tool_response);
            EventBody::ToolFinished(ToolFinished {
                tool_use_id,
                tool_name: tool_name?,
                outcome: if succeeded {
                    ToolOutcome::Succeeded
                } else {
                    ToolOutcome::Failed
                },
                child_session,
                agent_id,
                background_agent: succeeded
                    .then(|| tool_response.background_agent().map(str::to_owned))
                    .flatten(),
            })
        }
        "Stop" => EventBody::TurnFinished(TurnFinished {
            last_message_preview,
            background_subagents: background_tasks.map(background_subagents),
        }),
        "SubagentStart" => subagent(agent_id, agent_type, SubagentState::Started)?,
        "SubagentStop" => subagent(agent_id, agent_type, SubagentState::Stopped)?,
        "StopFailure" => EventBody::TurnFailed(TurnFailed { error }),
        "SessionEnd" => EventBody::SessionEnded(SessionEnded { reason }),
        _ => return None,
    })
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
        entrypoint: _,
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

/// A sub-agent starting or stopping. A compaction reports as a sub-agent with a blank type; it is
/// none, and sends nothing (HKH-P1b).
fn subagent(
    agent_id: Option<String>,
    agent_type: Option<String>,
    state: SubagentState,
) -> Option<EventBody> {
    Some(EventBody::SessionUpdated(SessionUpdated {
        subagent: Some(SubagentActivity {
            agent_id: agent_id?,
            agent_type: Some(agent_type?),
            state,
        }),
        ..SessionUpdated::default()
    }))
}

/// The sub-agents among `Stop`'s background tasks that still run, each once, in the order
/// listed. A background shell is no sub-agent, and a task with another status has finished.
fn background_subagents(tasks: Vec<BackgroundTask>) -> Vec<BackgroundSubagent> {
    let mut subagents: Vec<BackgroundSubagent> = Vec::new();
    for task in tasks {
        let running = task
            .status
            .as_deref()
            .is_none_or(|status| status == "running");
        if task.kind.as_deref() != Some("subagent") || !running {
            continue;
        }
        let Some(agent_id) = task.id else { continue };
        if subagents.iter().all(|listed| listed.agent_id != agent_id) {
            subagents.push(BackgroundSubagent {
                agent_id,
                agent_type: task.agent_type,
            });
        }
    }
    subagents
}

/// The session a Desktop start tool started, when a call of `tool_name` succeeded: the id its
/// response names, read with the call's full `title`, and that title cut like a host title.
fn child_session(
    succeeded: bool,
    tool_name: &str,
    input: Option<ToolInput>,
    response: &SessionIds,
) -> Option<ChildSession> {
    if !succeeded || !desktop::starts_session(tool_name) {
        return None;
    }
    let title = input.and_then(|input| input.title);
    let title = title.as_deref();
    let host_session_id = response.single(title)?;
    Some(ChildSession {
        host_session_id,
        title: title.and_then(lenient::cap_host_title),
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod timelines;
