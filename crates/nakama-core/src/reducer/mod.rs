//! The status reducer: a pure function from (session state, event) to session state (PRD 03
//! FR-8 to FR-13). No clock and no I/O: everything it knows comes from the events.
//!
//! # Status
//!
//! The status is derived from three things the events maintain:
//!
//! - **Ended** while the newest status event is `session.ended`. A newer event of any other kind
//!   reopens the session (for example `session.started` when a session is resumed).
//! - Otherwise **Needs you** while an [`Attention`] is open.
//! - Otherwise **Working** while a turn runs: from a prompt or any tool activity until the turn
//!   finishes or fails.
//! - Otherwise **Idle**.
//!
//! Transitions (FR-8):
//!
//! | Event                                                  | Effect                                           |
//! | ------------------------------------------------------ | ------------------------------------------------ |
//! | `turn.started`                                         | Working; closes any attention, clears the error  |
//! | `tool.started`, `tool.finished`                        | Working; closes attention they resolve (below)   |
//! | `attention.requested`                                  | Needs you, recording kind, details and since     |
//! | `attention.resolved`                                   | closes the matching attention                    |
//! | `turn.finished`                                        | Idle, unless an end-of-turn question is open     |
//! | `turn.failed`                                          | Idle with an error marker (FR-11)                |
//! | `session.started`                                      | Idle (a new or resumed process)                  |
//! | `session.ended`                                        | Ended                                            |
//! | `session.updated`                                      | facts only                                       |
//!
//! An attention is closed by a newer `turn.started`, `turn.failed` or session event, or by a newer
//! `tool.started`, `tool.finished` or `attention.resolved` **of the same tool call**. When either
//! side has no `tool_use_id`, any such event counts as the same call. An attention tied to one
//! tool call is not closed by another call's events: parallel tool calls fire their `PreToolUse`
//! hooks together, and the permission for the first is still pending (spec question Q7).
//!
//! An end-of-turn question ([`QuestionOrigin::EndOfTurn`], PRD 04 FR-8) is not closed by tool
//! events (its own tool returns at once) nor by `turn.finished`: the session stays Needs you with
//! its options until a new prompt, a failed turn, an `attention.resolved` or a session event
//! (FR-10). A newer `attention.requested` replaces the open attention; the reducer keeps one.
//!
//! # Ordering (spec question Q3, FR-12)
//!
//! Hooks run in separate processes, so events arrive out of order. Each event has an
//! [`OrderKey`]: its microsecond timestamp, then its hook [`precedence`] on ties. "Older" means a
//! strictly smaller key, and is judged per kind of state:
//!
//! 1. **Turn and session events** (`session.*` except `session.updated`, `turn.*`, and tool or
//!    attention events without a `tool_use_id`) are ignored when older than the newest status
//!    event applied so far, of any kind.
//! 2. **Tool-call events** (`tool.*`, `attention.*` with a `tool_use_id`) are judged against
//!    their own tool call and the turn: ignored when older than the newest event of that tool call
//!    or than the newest turn boundary (`turn.*`, `session.started`, `session.ended`), but not
//!    when older than another tool call's events. So a late `tool.finished` cannot undo a newer
//!    `turn.finished`, while a late `attention.requested` for a tool call still applies.
//! 3. **End-of-turn questions** are judged against the newest turn start (`turn.started`,
//!    `turn.failed`, `session.started`, `session.ended`) only, because they precede the
//!    `turn.finished` that leaves them open.
//! 4. **Facts** (title, working directory, plan, previews, …) are each their own kind of state:
//!    every fact keeps the value from the newest event that carried it ([`Fact`]), even when the
//!    rest of that event was too old to change the status.
//!
//! An event that passes these checks still only closes an attention that is older than itself.
//! Replaying the same events in the same order always gives the same state.

mod order;
mod state;

#[cfg(test)]
mod tests;

pub use order::{Fact, OrderKey, precedence};
pub use state::{Attention, RunningTool, SessionFacts, SessionState, Status, Subagent, TurnError};

use nakama_schema::{QuestionOrigin, SessionEvent};

/// Applies one event to a session's state, creating the session if this is its first event
/// (FR-9).
///
/// `state` must belong to the event's session.
#[must_use]
pub fn reduce(state: Option<SessionState>, event: &SessionEvent) -> SessionState {
    let mut state = state.unwrap_or_else(|| SessionState::new(event));
    state.apply(event);
    state
}

/// Applies a session's events in order, from nothing. `None` when there are no events.
pub fn replay<'a>(events: impl IntoIterator<Item = &'a SessionEvent>) -> Option<SessionState> {
    events
        .into_iter()
        .fold(None, |state, event| Some(reduce(state, event)))
}

/// Whether a question ends the turn rather than blocking inside it.
fn is_end_of_turn(request: &nakama_schema::AttentionRequest) -> bool {
    matches!(
        request,
        nakama_schema::AttentionRequest::Question {
            origin: QuestionOrigin::EndOfTurn,
            ..
        }
    )
}
