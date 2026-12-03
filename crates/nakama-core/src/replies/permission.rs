//! Permission decisions (RPL-1, PRD 09 FR-1 to FR-6): the app's side of a held
//! `PermissionRequest`.
//!
//! The hook helper sends a permission request's `attention.requested` event with a
//! `permission_decision` request and waits on the connection (spec question Q2). [`Decisions`]
//! answers those requests: each becomes a [`PendingDecision`], keyed by its attention event's id,
//! until one of these ends it:
//!
//! - the user decides in Nakama ([`Decisions::decide`]): the helper gets allow or deny;
//! - the helper stops waiting: Claude Code ended the hook (the user answered in the session, which
//!   sends it `SIGTERM`, or the hook's `timeout` passed), so its connection closed, or the
//!   request's own `timeout_ms` passed. The ingest server then drops the answer's future, which
//!   takes the decision off offer;
//! - the session moved on without it ([`Decisions::sessions_changed`]): its attention closed
//!   (the call finished or failed, the turn ended or was interrupted, a newer wait, the session
//!   ended) or the session was deleted. The helper gets `undecided`, prints the neutral answer and
//!   exits, if Claude Code had not ended it already.
//!
//! There is no time limit of Nakama's own: Claude Code bounds the hold (spec question Q82).
//!
//! Only permissions for a tool call are held. Questions (`AskUserQuestion`, end-of-turn
//! questions, MCP forms) and reminders are answered `undecided` at once; the helper never asks
//! for them.
//!
//! A held request of a session the ignore list hides is kept like any other: its events are not
//! stored, so the UI never offers it, and it ends when the user answers in the session.
//!
//! The ingest server does not learn whether an answer reached the helper (SCH-4): a decision made
//! in the instant the helper gives up is lost, and the session's next event shows what happened.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nakama_schema::{
    AttentionRequest, AttentionRequested, Decision, EventBody, Message, PermissionDecision,
    PermissionDecisionRequest, RejectReason, Rejection, Request, RequestBody, ResponseBody,
    SessionKey, Timestamp,
};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::ingest::{Responder, ResponseFuture};
use crate::reducer::SessionState;

/// A held permission request the user can still decide in Nakama.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingDecision {
    /// The id of the request's `attention.requested` event: what [`Decisions::decide`] takes.
    pub id: String,
    /// The session that asks.
    pub session: SessionKey,
    /// The sub-agent that asks; `None` for the main agent. A session's open attention of the
    /// same agent is this request's: an agent asks for one thing at a time.
    pub agent_id: Option<String>,
    /// The tool the permission is for.
    pub tool_name: Option<String>,
    /// When the helper saw the request: the attention's `since`.
    pub asked: Timestamp,
}

/// The user's decision in Nakama on a [`PendingDecision`]. Allowing is for this one call only
/// (PRD 09 FR-3): Nakama never writes a permission rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Run the tool call ("Allow once").
    Allow,
    /// Do not run it.
    Deny,
}

impl From<Choice> for Decision {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::Allow => Self::Allow,
            Choice::Deny => Self::Deny,
        }
    }
}

/// Why [`Decisions::decide`] did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideError {
    /// No held request has that id: it was answered elsewhere, the session moved on, or it was
    /// never held.
    NotPending,
}

impl std::fmt::Display for DecideError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPending => formatter.write_str("the permission request is no longer waiting"),
        }
    }
}

impl std::error::Error for DecideError {}

/// Called with every pending decision each time the set changes.
type Listener = Box<dyn Fn(Vec<PendingDecision>) + Send + Sync>;

/// The held permission requests and their answers. Cheap to clone: clones share the same set.
#[derive(Clone, Default)]
pub struct Decisions {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    pending: Mutex<HashMap<String, Entry>>,
    listener: Mutex<Option<Listener>>,
    /// Tells two entries of the same id apart, so a dropped answer removes only its own.
    serial: AtomicU64,
}

struct Entry {
    decision: PendingDecision,
    serial: u64,
    answer: oneshot::Sender<Decision>,
}

impl std::fmt::Debug for Decisions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Decisions")
            .field("pending", &self.pending())
            .finish_non_exhaustive()
    }
}

impl Decisions {
    /// No held requests yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls `listener` with every pending decision each time one is added or ends. It runs on
    /// whichever thread changed the set (the ingest server's tasks, its store thread, a command):
    /// it must return quickly and must not call back into this set.
    pub fn on_change(&self, listener: impl Fn(Vec<PendingDecision>) + Send + Sync + 'static) {
        *lock(&self.shared.listener) = Some(Box::new(listener));
    }

    /// The pending decisions, oldest first.
    #[must_use]
    pub fn pending(&self) -> Vec<PendingDecision> {
        let mut pending: Vec<_> = lock(&self.shared.pending)
            .values()
            .map(|entry| entry.decision.clone())
            .collect();
        pending.sort_by(|a, b| a.asked.cmp(&b.asked).then_with(|| a.id.cmp(&b.id)));
        pending
    }

    /// The responder for the ingest server ([`crate::ingest::IngestServer::with_responder`]).
    #[must_use]
    pub fn responder(&self) -> impl Responder + 'static {
        let decisions = self.clone();
        move |request: Request, messages: Vec<Message>| decisions.respond(&request, &messages)
    }

    /// Answers the held request `id` with the user's `choice`.
    ///
    /// # Errors
    ///
    /// [`DecideError::NotPending`] when no held request has that id.
    pub fn decide(&self, id: &str, choice: Choice) -> Result<(), DecideError> {
        let entry = lock(&self.shared.pending)
            .remove(id)
            .ok_or(DecideError::NotPending)?;
        // The helper may have hung up an instant ago; its answer is then lost (SCH-4).
        let _ = entry.answer.send(choice.into());
        self.changed();
        Ok(())
    }

    /// Takes the decisions of `changed` sessions off offer once their attention has closed: the
    /// call finished or failed, the turn ended, a newer wait, or the session ended. Their helpers
    /// get `undecided`. Call it with every batch's changed sessions (the ingest server's
    /// `on_change`).
    pub fn sessions_changed(&self, changed: &[SessionState]) {
        self.end_where(|decision| {
            changed
                .iter()
                .find(|state| state.key() == &decision.session)
                .is_some_and(|state| !waits_on(state, decision))
        });
    }

    /// Takes the decisions of deleted sessions off offer; their helpers get `undecided`.
    pub fn sessions_removed(&self, removed: &[SessionKey]) {
        self.end_where(|decision| removed.contains(&decision.session));
    }

    fn end_where(&self, ended: impl Fn(&PendingDecision) -> bool) {
        let entries: Vec<Entry> = {
            let mut pending = lock(&self.shared.pending);
            let ids: Vec<String> = pending
                .values()
                .filter(|entry| ended(&entry.decision))
                .map(|entry| entry.decision.id.clone())
                .collect();
            ids.iter().filter_map(|id| pending.remove(id)).collect()
        };
        if entries.is_empty() {
            return;
        }
        for entry in entries {
            let _ = entry.answer.send(Decision::Undecided);
        }
        self.changed();
    }

    fn respond(&self, request: &Request, messages: &[Message]) -> ResponseFuture {
        let RequestBody::PermissionDecision(PermissionDecisionRequest { event_id }) = &request.body;
        let Some(event) = messages
            .iter()
            .map(|Message::SessionEvent(event)| event)
            .find(|event| &event.id == event_id)
        else {
            return ready(rejected(
                "the batch has no event with the request's `event_id`",
            ));
        };
        let EventBody::AttentionRequested(body) = &event.body else {
            return ready(rejected(
                "the request's `event_id` names an event that is not `attention.requested`",
            ));
        };
        let Some(tool_name) = held_permission(body) else {
            return ready(answer(Decision::Undecided));
        };
        let decision = PendingDecision {
            id: event.id.clone(),
            session: event.session.clone(),
            agent_id: body.agent_id.clone(),
            tool_name: Some(tool_name.to_owned()),
            asked: event.timestamp,
        };
        self.hold(decision)
    }

    /// Adds `decision` and returns the future that answers it, which takes it off offer when it
    /// is dropped unanswered.
    fn hold(&self, decision: PendingDecision) -> ResponseFuture {
        let (sender, receiver) = oneshot::channel();
        let serial = self.shared.serial.fetch_add(1, Ordering::Relaxed);
        let id = decision.id.clone();
        let replaced = lock(&self.shared.pending).insert(
            id.clone(),
            Entry {
                decision,
                serial,
                answer: sender,
            },
        );
        // The same event sent twice: the older wait is answered `undecided`.
        if let Some(replaced) = replaced {
            let _ = replaced.answer.send(Decision::Undecided);
        }
        self.changed();
        let held = Held {
            decisions: self.clone(),
            id,
            serial,
        };
        Box::pin(async move {
            let _held = held;
            // A dropped sender (an entry replaced or ended) is no decision.
            answer(receiver.await.unwrap_or(Decision::Undecided))
        })
    }

    /// Removes `id`'s entry if it is still the one numbered `serial`: its helper stopped waiting.
    fn forget(&self, id: &str, serial: u64) {
        let removed = {
            let mut pending = lock(&self.shared.pending);
            let current = pending.get(id).is_some_and(|entry| entry.serial == serial);
            current && pending.remove(id).is_some()
        };
        if removed {
            self.changed();
        }
    }

    fn changed(&self) {
        let pending = self.pending();
        if let Some(listener) = lock(&self.shared.listener).as_ref() {
            listener(pending);
        }
    }
}

/// Takes a held request off offer when its answer's future is dropped unanswered.
struct Held {
    decisions: Decisions,
    id: String,
    serial: u64,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.decisions.forget(&self.id, self.serial);
    }
}

/// The tool of a permission request that can be held: Claude Code's `PermissionRequest` for one
/// tool call, which names its tool and not its call. Questions, MCP forms and reminders are not.
fn held_permission(body: &AttentionRequested) -> Option<&str> {
    match &body.request {
        AttentionRequest::Permission {
            tool_name: Some(tool_name),
            ..
        } if !body.reminder && body.tool_use_id.is_none() => Some(tool_name),
        _ => None,
    }
}

/// Whether `state` still waits on `decision`: an open permission attention of the same agent,
/// asked no later than the request. An agent waits on one thing at a time, so a newer wait of
/// it closes this one.
fn waits_on(state: &SessionState, decision: &PendingDecision) -> bool {
    state.attentions().iter().any(|attention| {
        attention.agent_id == decision.agent_id
            && matches!(attention.request, AttentionRequest::Permission { .. })
            && attention.since() <= decision.asked
    })
}

fn answer(decision: Decision) -> ResponseBody {
    ResponseBody::PermissionDecision(PermissionDecision { decision })
}

fn rejected(message: &str) -> ResponseBody {
    ResponseBody::Rejected(Rejection {
        reason: RejectReason::Invalid,
        message: message.to_owned(),
    })
}

fn ready(body: ResponseBody) -> Pin<Box<dyn Future<Output = ResponseBody> + Send>> {
    Box::pin(std::future::ready(body))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
