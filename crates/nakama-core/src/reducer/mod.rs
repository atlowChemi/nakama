//! The status reducer: a pure function from (session state, event) to session state (PRD 03
//! FR-8 to FR-13). No clock and no I/O: everything it knows comes from the events.
//!
//! # Ordering (spec question Q3, FR-12)
//!
//! Hooks run in separate processes, so a session's events arrive out of order. Each event has an
//! [`OrderKey`]: its microsecond timestamp, then its hook [`precedence`] on ties (the order Claude
//! Code fires the hooks within a turn, for example `tool.finished` before `turn.finished`).
//! "Older" means a strictly smaller key.
//!
//! "Older" is judged per kind of state. The reducer keeps, for each kind, the key of the newest
//! event of that kind it has seen, and a late event only raises the marks it is newer than:
//!
//! - session starts, session ends, turn starts, turn finishes and turn failures;
//! - activity: `turn.started`, `tool.*`, and `attention.requested` other than an end-of-turn
//!   question;
//! - per tool call, its newest `tool.started`, `tool.finished` and `attention.resolved`, the
//!   sub-agent that made it and what ties a request that cannot name it to it, plus the same for
//!   events with no `tool_use_id`;
//! - per sub-agent, its newest tool event and its newest stop, and for the running sub-agents its
//!   newest start and type, plus the newest background list a `turn.finished` carried
//!   ([`SessionState::running_subagents`], HKH-6);
//! - every `attention.requested` that nothing has settled for good, and the newest
//!   `tool.started`, with its details;
//! - each fact (title, working directory, plan, previews, …), which keeps the value from the
//!   newest event that carried it ([`Fact`]);
//! - the host session (Claude Desktop's session id), the project folder and the starting working
//!   directory, which stay where the session started ([`StartFact`]): the newest
//!   `session.started` that carried one, else the oldest event that did. The working directory
//!   follows the shell (`cd`); these do not, so Home groups a session in one project card for its
//!   whole life.
//!
//! One fact is not set by the session's own events: its place in its host session
//! ([`SessionState::set_host_link`]): whether it is one of that host session's own sessions or
//! nested in another session's process, and the parent linked through the host session. The store
//! decides it from every session that reported the same host session id and the calls that
//! started it, and recomputes it whenever one of those changes, so the result does not depend on
//! the order events arrive in.
//!
//! The title ([`SessionState::title`]) is the agent's reported (custom) title, else the host
//! app's title, else the title the starting call gave the session.
//!
//! Status, attention, running tool and error marker are then derived from these marks, so a late
//! event can never undo a newer one of a kind it is compared with: a late `tool.finished` cannot
//! undo a newer `turn.finished`, a late `turn.finished` still ends the turn unless newer activity
//! followed, and a late `attention.requested` for a tool call still applies unless something newer
//! closed it. For events with distinct timestamps the result does not depend on the order they
//! arrive in, and applying an event twice changes nothing.
//!
//! **Accepted limit:** a tie is ordered by precedence, which is right within a turn but not across
//! turns. A `turn.started` in the same microsecond as the previous `turn.finished` sorts before it,
//! so the session reads Idle until the next tool event (it still closes an open end-of-turn
//! question).
//!
//! # Status
//!
//! In order of priority:
//!
//! - **Ended** while the newest `session.ended` is newer than the newest `session.started`. Ended
//!   has no way out except a newer `session.started` (a resumed session), a newer event of
//!   another process than the one the end ended (a resume whose `session.started` Nakama never
//!   got: it was not running, or the hook was lost), or, after a stale end ([`STALE_REASON`]) or an
//!   end for the ignore list ([`IGNORED_REASON`]), any newer event. An end names its process by
//!   its PID; an older process exit end that names none ([`crate::liveness::PROCESS_EXITED_REASON`])
//!   counts any process's newer event, and liveness ends the session again if that process is
//!   gone. Ends of other producers that name no process stay hard.
//! - **Needs you** while any wait is open ("Attention", below).
//! - **Working** while the newest activity is newer than the newest turn end (`turn.finished`,
//!   `turn.failed` or `session.started`).
//! - **Idle** otherwise, with an error marker while the newest turn end is a `turn.failed` (FR-11).
//!
//! Transitions (FR-8):
//!
//! | Event                           | Effect                                                     |
//! | ------------------------------- | ---------------------------------------------------------- |
//! | `turn.started`                  | Working; closes the main agent's waits, clears the error   |
//! | `tool.started`, `tool.finished` | Working; closes an older wait of the same call             |
//! | `attention.requested`           | Needs you, recording kind, details and since (FR-13)       |
//! | `attention.resolved`            | closes an older wait of the same call or MCP dialog        |
//! | `attention.resolved` (`no_reminder`) | the same, unless a reminder joined the wait (HKH-9)   |
//! | `turn.finished`                 | Idle, unless an end-of-turn question or a sub-agent waits  |
//! | `turn.failed`                   | Idle with an error marker (FR-11)                          |
//! | `session.started`               | Idle (a new or resumed process)                            |
//! | `session.ended`                 | Ended                                                      |
//! | `session.updated`               | facts; a sub-agent stopping closes its waits               |
//!
//! # Attention (FR-13, spec questions Q4, Q7 and Q48)
//!
//! The session needs you while any wait is open, at most one per agent (the main agent and each
//! sub-agent): the requests are grouped into waits, one per tool call, whichever hook described
//! it (Claude Code's `PermissionRequest` names no call, so it is tied to its `tool.started` by
//! prompt, agent, tool and input digest, in either arrival order; its `Notification` 6 s later
//! is a reminder that joins it). A main-agent wait closes on a new prompt or turn end, a
//! sub-agent's only on its own call's events or its stop. Claude Code reports no answer to a
//! permission prompt, so the backend writes one when no reminder came within the grace
//! ([`crate::answered`]); it closes the wait only while no reminder joined it. The rules are in `state/attention.rs`;
//! [`SessionState::attention`] is the wait the session has waited on longest.
//!
//! # Unread (FR-18b, spec questions Q29 and Q52)
//!
//! An Idle session is Unread when its agent posted a message the user has not seen: the newest
//! `turn.finished` that carried a message (a mark like the others) is newer than the user's last
//! prompt, session start or end, and later than when the user last saw the session. When the user
//! saw it is not an event: the store records it ([`SessionState::mark_seen`]) and keeps it with the
//! session. Unread is derived, so it is never set while the session needs the user, works or has
//! ended.

mod order;
mod state;

#[cfg(test)]
mod tests;

pub use order::{Fact, OrderKey, Seen, StartFact, precedence};
pub use state::{
    ASK_USER_QUESTION, Attention, BaseChild, BaseFolder, HostLink, Launch, ParentLink,
    RunningSubagent, RunningTool, SessionBase, SessionFacts, SessionState, StartedSession, Status,
    Subagents, TurnError, UnremindedPermission,
};

/// The `session.ended` reason of a stale end, which the backend writes for a session that went
/// silent with nothing to watch its process (PRD 03 FR-16, `crate::retention`). Unlike any other
/// end, it is soft: any newer event revives the session, since a stale session may only have
/// been quiet (spec question Q49).
pub const STALE_REASON: &str = "stale";

/// The `session.ended` reason the backend writes for a session the ignore list came to hide
/// (`crate::ignore`): its later events are dropped, so it would otherwise stay as it was. Soft like
/// a stale end: if the entry is removed, the session's next event revives it.
pub const IGNORED_REASON: &str = "ignored";

/// Whether a `session.ended` with `reason` is soft: the backend's own ends for a session it could
/// not watch, which any newer event revives.
fn is_soft_end(reason: Option<&str>) -> bool {
    matches!(reason, Some(STALE_REASON | IGNORED_REASON))
}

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
