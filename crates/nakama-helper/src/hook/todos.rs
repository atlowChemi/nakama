//! Claude Code's todo list as the session's plan (PRD 04 FR-9).
//!
//! `TodoWrite` sends the whole list on every call (`todos: [{content, status, activeForm}]`, status
//! `pending`, `in_progress` or `completed`): its `PreToolUse` becomes the session's plan, as
//! Desktop's `update_plan` does ([`super::desktop`]). Only each todo's text and status are read.
//! A sub-agent's list is its own and is left out, so it never replaces the session's plan.
//!
//! Newer Claude Code versions keep tasks with `TaskCreate` and `TaskUpdate` instead. Those calls
//! change one task at a time by an id that only the tool's response gives, so the helper cannot
//! rebuild the list from them; the transcript reader will (CNV-1).

use nakama_schema::{EventBody, SessionUpdated};

use super::desktop;
use super::payload::HookPayload;

/// Claude Code's tool that writes the session's todo list.
pub const TODO_WRITE: &str = "TodoWrite";

/// Whether a `PreToolUse` is one [`body`] maps: the main agent's `TodoWrite` with its list.
pub fn enriches(payload: &HookPayload) -> bool {
    payload.tool_name.as_deref() == Some(TODO_WRITE)
        && payload.agent_id.is_none()
        && payload
            .tool_input
            .as_ref()
            .is_some_and(|input| input.todos.is_some())
}

/// The plan of a `PreToolUse` that [`enriches`].
pub fn body(payload: HookPayload) -> Option<EventBody> {
    let todos = payload.tool_input?.todos?;
    Some(EventBody::SessionUpdated(SessionUpdated {
        plan: Some(desktop::plan(&todos)),
        ..SessionUpdated::default()
    }))
}
