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
//!   sends it `SIGTERM`), so its connection closed, or the request's own `timeout_ms` passed. The
//!   ingest server then drops the answer's future, which takes the decision off offer, and says
//!   which of the two it was ([`crate::ingest::Responder::unanswered`]);
//! - the session moved on without it ([`Decisions::sessions_changed`]): its attention closed
//!   (the call finished or failed, the turn ended or was interrupted, a newer wait, the session
//!   ended) or the session was deleted. The helper gets `undecided`, prints the neutral answer and
//!   exits, if Claude Code had not ended it already;
//! - the app quits ([`Decisions::end_all`]): every helper gets `undecided` at once.
//!
//! A request is held only while its session waits on it. [`Decisions`] keeps each session's open
//! permission waits as [`Decisions::sessions_changed`] reports them, and the ingest server reports
//! a batch's sessions before it asks for the batch's answer. So a request whose wait another
//! connection's batch closed in between (the call finished, the turn ended) is answered
//! `undecided` at once instead of being offered. The waits and the pending decisions share one
//! lock, so a batch committed while a request is being held either ends it or comes after it.
//! A session the ignore list hides never reaches `on_change`, so it has no waits: its requests
//! are answered `undecided` at once, and the user answers in the session.
//!
//! There is no time limit of Nakama's own: Claude Code bounds the hold (spec question Q82).
//!
//! Permissions for a tool call are held, and Claude Code's own questions (`AskUserQuestion`,
//! spec question Q84): Claude Code fires `PermissionRequest` for one too, and the helper holds
//! it so a picked option can answer it ([`Choice::Answer`]), or the user's own words, as Claude
//! Code's picker offers with "Other" ([`Choice::Other`]). A picked option must be one of the
//! question's own, matched exactly as the agent wrote it, and a permission takes only allow or
//! deny ([`DecideError::Mismatch`]); typed words must not be blank and are at most
//! [`MAX_CHARS`] characters, as a message. A question answered in the session ends no hook (probe
//! Q-8: no hang-up, no signal), so its hold ends with the session's next event
//! ([`Decisions::sessions_changed`]), as a permission's does. End-of-turn
//! questions, MCP forms and reminders are answered `undecided` at once; the helper never asks for
//! them.
//!
//! The ingest server does not learn whether an answer reached the helper (SCH-4): a decision made
//! in the instant the helper gives up is lost, and the session's next event shows what happened.
//!
//! # Resolving the wait (RPL-2, PRD 09 FR-4, FR-5 and AC-7)
//!
//! Claude Code fires no hook when its prompt is answered: Allow shows only as the call's
//! `PostToolUse` once the tool finished, and Deny in the terminal fires nothing at all (HKH-P1).
//! But a held request that ends by the user's decision in Nakama, or by the helper hanging up
//! (the user answered in the session, which sends it `SIGTERM`), means the prompt is closed. So
//! [`Decisions`] then writes Nakama's own `attention.resolved` for the wait's call, through the
//! writer the app gives it ([`Decisions::write_resolutions`]), and every surface leaves Needs you
//! at once. A wait not tied to its call yet gets none: the session's next event closes it. A
//! request the session moved on from needs none.
//!
//! A request whose `timeout_ms` passed gets none either: the prompt may still be open in the
//! session. The helper sends a `timeout_ms` a margin under the hook's `timeout`, so the request
//! times out here before Claude Code ends the hook, and a hang-up means the user answered (or the
//! helper died, which cannot be told apart from it).
//!
//! # What was decided (RPL-2)
//!
//! [`Decisions`] remembers the last [`DECIDED_KEPT`] requests decided in Nakama
//! ([`DecidedRequest`]) and reports them with the pending set, so every window says what was
//! chosen, not only the one where the user chose it.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nakama_schema::{
    AttentionRequest, AttentionRequested, AttentionResolved, Decision, EventBody, Message,
    PermissionDecision, PermissionDecisionRequest, QuestionOrigin, RejectReason, Rejection,
    ReportingTool, Request, RequestBody, ResponseBody, SCHEMA_VERSION, SessionEvent, SessionKey,
    Timestamp,
};
use serde::Serialize;
use tokio::sync::oneshot;

use nakama_schema::request::is_blank;

use super::message::MAX_CHARS;

use crate::ingest::{Responder, ResponseFuture, Unanswered};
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
    /// The tool the permission is for; `AskUserQuestion` for a held question.
    pub tool_name: Option<String>,
    /// When the helper saw the request: the attention's `since`.
    pub asked: Timestamp,
    /// When the wait this request answers began: the `since` of its session's open attention,
    /// as every surface keys that wait. A decision names it ([`Decisions::decide`]), so one made
    /// on a card for an older wait never answers a newer request of the same agent.
    pub wait: Timestamp,
    /// The labels a held question offers, as the agent wrote them, untrimmed: the only answers
    /// [`Decisions::decide`] takes for it. Empty for a permission.
    pub options: Vec<String>,
}

impl PendingDecision {
    /// Whether this is Claude Code's own question (`AskUserQuestion`), answered with an option.
    #[must_use]
    pub fn is_question(&self) -> bool {
        self.tool_name.as_deref() == Some(ASK_USER_QUESTION)
    }
}

/// Claude Code's question tool, whose `PermissionRequest` is held as a question (Q84).
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// The user's decision in Nakama on a [`PendingDecision`]. Allowing is for this one call only
/// (PRD 09 FR-3): Nakama never writes a permission rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// Run the tool call ("Allow once").
    Allow,
    /// Do not run it.
    Deny,
    /// Answer a held question with the option labelled so (Q84).
    Answer(String),
    /// Answer a held question with the user's own words, as typed ("Other").
    Other(String),
}

impl Choice {
    /// Whether this answers a question rather than a permission.
    const fn answers(&self) -> bool {
        matches!(self, Self::Answer(_) | Self::Other(_))
    }
}

impl From<Choice> for Decision {
    fn from(choice: Choice) -> Self {
        match choice {
            Choice::Allow => Self::Allow,
            Choice::Deny => Self::Deny,
            Choice::Answer(option) => Self::Answer { option },
            Choice::Other(text) => Self::Other { text },
        }
    }
}

/// How many decided requests [`Decisions`] remembers; the oldest go first.
pub const DECIDED_KEPT: usize = 64;

/// How many requests dropped unanswered wait for [`Responder::unanswered`] to say why. The ingest
/// server says so right after the drop, so only a stopped server leaves any behind.
const DROPPED_KEPT: usize = 16;

/// A request the user decided in Nakama, remembered after it ended (module docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DecidedRequest {
    /// The request as it was pending.
    pub request: PendingDecision,
    /// What the user chose.
    pub choice: Choice,
}

/// Why [`Decisions::decide`] did nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecideError {
    /// No held request has that id: it was answered elsewhere, the session moved on, or it was
    /// never held.
    NotPending,
    /// The choice does not fit the request: an option for a permission, allow or deny for a
    /// question, or a label the question does not offer. The request stays pending.
    Mismatch,
    /// The words typed for "Other" are blank. The request stays pending.
    Empty,
    /// The words typed for "Other" are longer than [`MAX_CHARS`] characters. The request stays
    /// pending.
    TooLong,
}

impl std::fmt::Display for DecideError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPending => formatter.write_str("the permission request is no longer waiting"),
            Self::Mismatch => formatter.write_str("the choice does not fit the request"),
            Self::Empty => formatter.write_str("the answer is empty"),
            Self::TooLong => formatter.write_str("the answer is too long"),
        }
    }
}

impl std::error::Error for DecideError {}

/// Called with every pending decision, and the decided ones remembered, each time either changes.
type Listener = Box<dyn Fn(Vec<PendingDecision>, Vec<DecidedRequest>) + Send + Sync>;

/// Writes Nakama's own events to the store ([`Decisions::write_resolutions`]).
type Writer = Box<dyn Fn(SessionEvent) + Send + Sync>;

/// The held permission requests and their answers. Cheap to clone: clones share the same set.
#[derive(Clone, Default)]
pub struct Decisions {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    /// Locked after `listener` when both are needed ([`Decisions::changed`]), never before.
    book: Mutex<Book>,
    listener: Mutex<Option<Listener>>,
    /// Never locked while `book` or `listener` is.
    writer: Mutex<Option<Writer>>,
    /// Tells two entries of the same id apart, so a dropped answer removes only its own.
    serial: AtomicU64,
}

/// The pending decisions and the waits they belong to, under one lock.
#[derive(Default)]
struct Book {
    pending: HashMap<String, Entry>,
    /// Each session's open permission waits, as the last committed batch left them. Sessions
    /// with none are left out.
    waits: HashMap<SessionKey, Vec<Wait>>,
    /// The last [`DECIDED_KEPT`] requests decided in Nakama, oldest first.
    decided: VecDeque<DecidedRequest>,
    /// Requests whose answer's future was dropped unanswered, until the ingest server says why.
    dropped: VecDeque<PendingDecision>,
}

impl Book {
    /// Whether `decision`'s session still waits on it: the wait it was held for
    /// ([`PendingDecision::wait`]) is still the agent's open wait it belongs to. An agent waits
    /// on one thing at a time, so a newer wait of it closes this one.
    fn waits_on(&self, decision: &PendingDecision) -> bool {
        self.wait_of(decision)
            .is_some_and(|wait| wait.since == decision.wait)
    }

    /// The open wait `decision` belongs to: the newest of its agent asked no later than it.
    fn wait_of(&self, decision: &PendingDecision) -> Option<&Wait> {
        self.waits
            .get(&decision.session)?
            .iter()
            .filter(|wait| wait.agent_id == decision.agent_id && wait.since <= decision.asked)
            .max_by_key(|wait| wait.since)
    }

    /// Nakama's own `attention.resolved` for the call of `decision`'s wait, `None` when the wait
    /// is not tied to its call or no longer open.
    fn resolution(&self, decision: &PendingDecision) -> Option<SessionEvent> {
        let wait = self.wait_of(decision)?;
        let tool_use_id = wait.tool_use_id.clone()?;
        // After the request in any case, so it is newer than the wait it closes.
        let timestamp = Timestamp::now().max(Timestamp::from_micros(
            decision.asked.as_micros().saturating_add(1),
        ));
        Some(SessionEvent {
            schema_version: SCHEMA_VERSION,
            id: format!("nakama-resolved-{}", decision.id),
            timestamp,
            session: decision.session.clone(),
            tool: wait.tool.clone(),
            pid: None,
            cwd: None,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
            body: EventBody::AttentionResolved(AttentionResolved {
                tool_use_id: Some(tool_use_id),
                ..AttentionResolved::default()
            }),
        })
    }

    /// Removes and returns the entries `ended` picks.
    fn take_where(&mut self, ended: impl Fn(&Self, &PendingDecision) -> bool) -> Vec<Entry> {
        let ids: Vec<String> = self
            .pending
            .values()
            .filter(|entry| ended(self, &entry.decision))
            .map(|entry| entry.decision.id.clone())
            .collect();
        ids.iter()
            .filter_map(|id| self.pending.remove(id))
            .collect()
    }
}

/// An open permission attention: which agent asks, since when, and for which call when known.
struct Wait {
    agent_id: Option<String>,
    since: Timestamp,
    tool_use_id: Option<String>,
    /// The tool that reports the session, for Nakama's own events about it.
    tool: ReportingTool,
}

/// `state`'s open permission waits.
fn waits(state: &SessionState) -> Vec<Wait> {
    let tool = state
        .facts()
        .tool
        .get()
        .cloned()
        .unwrap_or(ReportingTool::Unknown { process_name: None });
    state
        .attentions()
        .iter()
        .filter(|attention| held_kind(&attention.request))
        .map(|attention| Wait {
            agent_id: attention.agent_id.clone(),
            since: attention.since(),
            tool_use_id: attention.tool_use_id.clone(),
            tool: tool.clone(),
        })
        .collect()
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

    /// Calls `listener` with every pending decision ([`Decisions::pending`]) and the decided ones
    /// remembered ([`Decisions::decided`]) each time one is added or ends. It runs on whichever
    /// thread changed the set (the ingest server's tasks, its store thread, a command): it must
    /// return quickly and must not call back into this set.
    pub fn on_change(
        &self,
        listener: impl Fn(Vec<PendingDecision>, Vec<DecidedRequest>) + Send + Sync + 'static,
    ) {
        *lock(&self.shared.listener) = Some(Box::new(listener));
    }

    /// Writes Nakama's own `attention.resolved` through `write` each time a held request ends
    /// because the user answered it, here or in the session (module docs): decided here, or the
    /// helper hung up. `write` must not block: it is called from the ingest server's tasks and
    /// from commands.
    pub fn write_resolutions(&self, write: impl Fn(SessionEvent) + Send + Sync + 'static) {
        *lock(&self.shared.writer) = Some(Box::new(write));
    }

    /// The pending decisions, oldest first.
    #[must_use]
    pub fn pending(&self) -> Vec<PendingDecision> {
        let mut pending: Vec<_> = lock(&self.shared.book)
            .pending
            .values()
            .map(|entry| entry.decision.clone())
            .collect();
        pending.sort_by(|a, b| a.asked.cmp(&b.asked).then_with(|| a.id.cmp(&b.id)));
        pending
    }

    /// The requests decided in Nakama, the last [`DECIDED_KEPT`], oldest first.
    #[must_use]
    pub fn decided(&self) -> Vec<DecidedRequest> {
        lock(&self.shared.book).decided.iter().cloned().collect()
    }

    /// The responder for the ingest server ([`crate::ingest::IngestServer::with_responder`]).
    #[must_use]
    pub fn responder(&self) -> impl Responder + 'static {
        Answering(self.clone())
    }

    /// Answers the held request `id` with the user's `choice`.
    ///
    /// `wait` is when the wait the user answered began ([`PendingDecision::wait`]): a request
    /// held for another wait, such as the agent's next one after the user's card went stale, is
    /// not answered.
    ///
    /// # Errors
    ///
    /// [`DecideError::NotPending`] when no held request has that id, or it answers another wait;
    /// [`DecideError::Mismatch`], [`DecideError::Empty`] or [`DecideError::TooLong`] when
    /// `choice` cannot answer it.
    pub fn decide(&self, id: &str, wait: Timestamp, choice: Choice) -> Result<(), DecideError> {
        let (entry, resolution) = {
            let mut book = lock(&self.shared.book);
            let held = book
                .pending
                .get(id)
                .filter(|held| held.decision.wait == wait)
                .ok_or(DecideError::NotPending)?;
            if held.decision.is_question() != choice.answers() {
                return Err(DecideError::Mismatch);
            }
            match &choice {
                Choice::Answer(label) if !held.decision.options.contains(label) => {
                    return Err(DecideError::Mismatch);
                }
                Choice::Other(text) if is_blank(text) => return Err(DecideError::Empty),
                Choice::Other(text) if text.chars().nth(MAX_CHARS).is_some() => {
                    return Err(DecideError::TooLong);
                }
                _ => {}
            }
            let entry = book.pending.remove(id).ok_or(DecideError::NotPending)?;
            let resolution = book.resolution(&entry.decision);
            book.decided.push_back(DecidedRequest {
                request: entry.decision.clone(),
                choice: choice.clone(),
            });
            if book.decided.len() > DECIDED_KEPT {
                book.decided.pop_front();
            }
            (entry, resolution)
        };
        // The helper may have hung up an instant ago; its answer is then lost (SCH-4).
        let _ = entry.answer.send(choice.into());
        self.changed();
        self.write(resolution);
        Ok(())
    }

    /// Writes Nakama's own event, if there is one and a writer.
    fn write(&self, event: Option<SessionEvent>) {
        if let Some(event) = event
            && let Some(write) = lock(&self.shared.writer).as_ref()
        {
            write(event);
        }
    }

    /// Takes the decisions of `changed` sessions off offer once their attention has closed: the
    /// call finished or failed, the turn ended, a newer wait, or the session ended. Their helpers
    /// get `undecided`. Call it with every batch's changed sessions (the ingest server's
    /// `on_change`).
    ///
    /// The ingest server calls it before it asks for a batch's answer, so a request is held only
    /// while the session, as last committed, still waits on it.
    pub fn sessions_changed(&self, changed: &[SessionState]) {
        let ended = {
            let mut book = lock(&self.shared.book);
            for state in changed {
                let open = waits(state);
                if open.is_empty() {
                    book.waits.remove(state.key());
                } else {
                    book.waits.insert(state.key().clone(), open);
                }
            }
            book.take_where(|book, decision| {
                changed.iter().any(|state| state.key() == &decision.session)
                    && !book.waits_on(decision)
            })
        };
        self.end(ended);
    }

    /// Takes the decisions of deleted sessions off offer; their helpers get `undecided`.
    pub fn sessions_removed(&self, removed: &[SessionKey]) {
        let ended = {
            let mut book = lock(&self.shared.book);
            for key in removed {
                book.waits.remove(key);
            }
            book.decided
                .retain(|decided| !removed.contains(&decided.request.session));
            book.take_where(|_, decision| removed.contains(&decision.session))
        };
        self.end(ended);
    }

    /// Takes every decision off offer; their helpers get `undecided` and print the neutral
    /// answer. The app calls it as it quits, so stopping the ingest server need not wait for
    /// held connections.
    pub fn end_all(&self) {
        let ended = lock(&self.shared.book)
            .pending
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        self.end(ended);
    }

    /// Answers `entries` `undecided` and reports the change.
    fn end(&self, entries: Vec<Entry>) {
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
        let options = match &body.request {
            AttentionRequest::Question { options, .. } => {
                options.iter().map(|option| option.label.clone()).collect()
            }
            _ => Vec::new(),
        };
        let decision = PendingDecision {
            id: event.id.clone(),
            session: event.session.clone(),
            agent_id: body.agent_id.clone(),
            tool_name: Some(tool_name.to_owned()),
            asked: event.timestamp,
            // Set from the open wait it belongs to once it is held.
            wait: event.timestamp,
            options,
        };
        self.hold(decision)
    }

    /// Adds `decision` and returns the future that answers it, which takes it off offer when it
    /// is dropped unanswered. A request its session no longer waits on is answered `undecided`
    /// at once: another batch closed the wait after this one's, or the session was never
    /// reported (the ignore list hides it).
    fn hold(&self, mut decision: PendingDecision) -> ResponseFuture {
        let (sender, receiver) = oneshot::channel();
        let serial = self.shared.serial.fetch_add(1, Ordering::Relaxed);
        let id = decision.id.clone();
        let replaced = {
            let mut book = lock(&self.shared.book);
            let Some(wait) = book.wait_of(&decision).map(|wait| wait.since) else {
                return ready(answer(Decision::Undecided));
            };
            decision.wait = wait;
            book.pending.insert(
                id.clone(),
                Entry {
                    decision,
                    serial,
                    answer: sender,
                },
            )
        };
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
    /// Whether the session's own prompt was answered depends on why, which the ingest server says
    /// next ([`Decisions::unanswered`]), so the request waits for it in `dropped`.
    fn forget(&self, id: &str, serial: u64) {
        let removed = {
            let mut book = lock(&self.shared.book);
            let current = book
                .pending
                .get(id)
                .is_some_and(|entry| entry.serial == serial);
            let removed = current.then(|| book.pending.remove(id)).flatten();
            if let Some(entry) = &removed {
                book.dropped.push_back(entry.decision.clone());
                if book.dropped.len() > DROPPED_KEPT {
                    book.dropped.pop_front();
                }
            }
            removed.is_some()
        };
        if removed {
            self.changed();
        }
    }

    /// The ingest server dropped `request`'s answer for `why`. A hang-up means the user answered
    /// in the session: its wait gets Nakama's own `attention.resolved`. A timeout or a protocol
    /// error says nothing about the prompt, so the session's next event closes it (module docs).
    fn unanswered(&self, request: &Request, why: Unanswered) {
        let RequestBody::PermissionDecision(PermissionDecisionRequest { event_id }) = &request.body;
        let resolution = {
            let mut book = lock(&self.shared.book);
            let Some(at) = book
                .dropped
                .iter()
                .position(|decision| &decision.id == event_id)
            else {
                return;
            };
            let decision = book.dropped.remove(at);
            decision
                .filter(|_| why == Unanswered::HungUp)
                .and_then(|decision| book.resolution(&decision))
        };
        self.write(resolution);
    }

    /// Reports the pending set to the listener. The set is read with the listener's lock held,
    /// so changes on different threads are reported in the order the set changed: the last
    /// report is always the current set. Callers must not hold the book's lock.
    fn changed(&self) {
        let listener = lock(&self.shared.listener);
        if let Some(listener) = listener.as_ref() {
            listener(self.pending(), self.decided());
        }
    }
}

/// [`Decisions`] as the ingest server's responder.
struct Answering(Decisions);

impl Responder for Answering {
    fn respond(&self, request: Request, messages: Vec<Message>) -> ResponseFuture {
        self.0.respond(&request, &messages)
    }

    fn unanswered(&self, request: &Request, why: Unanswered) {
        self.0.unanswered(request, why);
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

/// Whether a wait on `request` can have a held request: a permission, or Claude Code's own
/// question (Q84).
fn held_kind(request: &AttentionRequest) -> bool {
    matches!(
        request,
        AttentionRequest::Permission { .. }
            | AttentionRequest::Question {
                origin: QuestionOrigin::AskUserQuestion,
                ..
            }
    )
}

/// The tool of a request that can be held: Claude Code's `PermissionRequest` for one tool call,
/// which names its tool and not its call, or for an `AskUserQuestion` (Q84). Other questions, MCP
/// forms and reminders are not.
fn held_permission(body: &AttentionRequested) -> Option<&str> {
    if body.reminder || body.tool_use_id.is_some() {
        return None;
    }
    match &body.request {
        AttentionRequest::Permission {
            tool_name: Some(tool_name),
            ..
        } => Some(tool_name),
        AttentionRequest::Question {
            origin: QuestionOrigin::AskUserQuestion,
            ..
        } => Some(ASK_USER_QUESTION),
        _ => None,
    }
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
