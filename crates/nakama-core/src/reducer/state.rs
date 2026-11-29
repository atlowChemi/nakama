//! Session state and how each event changes it. The rules are documented on the parent module.

use std::collections::BTreeMap;

use nakama_schema::{
    AttentionRequest, AttentionRequested, EventBody, Plan, ReportingTool, SessionEvent, SessionKey,
    SubagentState, Timestamp, ToolStarted,
};

use super::is_end_of_turn;
use super::order::{Fact, OrderKey};

/// A session's status (spec: Data model and schema › Session status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// Turn finished, nothing blocked.
    Idle,
    /// Mid-turn.
    Working,
    /// Blocked on the user: a permission or a question.
    NeedsYou,
    /// Closed, or its process is gone.
    Ended,
}

/// Why a session needs the user, and since when (FR-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attention {
    /// The permission (tool and summary) or question (with options) the session waits on.
    pub request: AttentionRequest,
    /// The tool call the attention belongs to, when known.
    pub tool_use_id: Option<String>,
    key: OrderKey,
}

impl Attention {
    /// When the session started waiting.
    #[must_use]
    pub const fn since(&self) -> Timestamp {
        self.key.timestamp()
    }

    /// Whether this is a question that ended the turn (PRD 04 FR-8).
    #[must_use]
    pub fn is_end_of_turn(&self) -> bool {
        is_end_of_turn(&self.request)
    }
}

/// The error marker a failed turn leaves on an Idle session (FR-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnError {
    /// The error, as the agent reported it.
    pub message: Option<String>,
    /// When the turn failed.
    pub at: Timestamp,
}

/// The tool call a session is running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningTool {
    /// The agent's id for the call.
    pub tool_use_id: Option<String>,
    /// The tool's name.
    pub tool_name: String,
    /// A one-line summary of the call.
    pub summary: Option<String>,
    key: OrderKey,
}

impl RunningTool {
    /// When the call started.
    #[must_use]
    pub const fn since(&self) -> Timestamp {
        self.key.timestamp()
    }
}

/// A sub-agent of a session, as last reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subagent {
    /// The sub-agent's type, as the agent names it.
    pub agent_type: Option<String>,
    /// Whether it is running.
    pub running: bool,
}

/// Facts about a session that events carry. Each keeps the value from the newest event that
/// carried it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFacts {
    /// The tool whose hooks report the session (spec question Q28).
    pub tool: Fact<ReportingTool>,
    /// PID of the agent process.
    pub pid: Fact<u32>,
    /// The working directory.
    pub cwd: Fact<String>,
    /// The session that started this one.
    pub parent_session: Fact<SessionKey>,
    /// Path of the session's inbox socket.
    pub inbox_socket: Fact<String>,
    /// The session's title.
    pub title: Fact<String>,
    /// Path of the transcript file.
    pub transcript_path: Fact<String>,
    /// The agent's permission mode.
    pub permission_mode: Fact<String>,
    /// The agent's reasoning effort.
    pub effort: Fact<String>,
    /// The agent's current plan.
    pub plan: Fact<Plan>,
    /// The start of the last prompt.
    pub last_prompt_preview: Fact<String>,
    /// The start of the agent's last message.
    pub last_message_preview: Fact<String>,
    /// Why the session last ended.
    pub end_reason: Fact<String>,
    /// Sub-agents by id.
    pub subagents: BTreeMap<String, Fact<Subagent>>,
}

impl SessionFacts {
    /// Ids of the sub-agents that are running.
    pub fn running_subagents(&self) -> impl Iterator<Item = &str> {
        self.subagents
            .iter()
            .filter(|(_, fact)| fact.get().is_some_and(|agent| agent.running))
            .map(|(id, _)| id.as_str())
    }

    fn apply(&mut self, event: &SessionEvent, at: OrderKey) {
        self.tool.set(event.tool.clone(), at);
        self.pid.set_some(event.pid.as_ref(), at);
        self.cwd.set_some(event.cwd.as_ref(), at);
        self.parent_session
            .set_some(event.parent_session.as_ref(), at);
        self.inbox_socket.set_some(event.inbox_socket.as_ref(), at);

        match &event.body {
            EventBody::SessionStarted(body) => {
                self.title.set_some(body.title.as_ref(), at);
                self.transcript_path
                    .set_some(body.transcript_path.as_ref(), at);
                self.permission_mode
                    .set_some(body.permission_mode.as_ref(), at);
                self.effort.set_some(body.effort.as_ref(), at);
            }
            EventBody::SessionUpdated(body) => {
                self.title.set_some(body.title.as_ref(), at);
                self.transcript_path
                    .set_some(body.transcript_path.as_ref(), at);
                self.permission_mode
                    .set_some(body.permission_mode.as_ref(), at);
                self.effort.set_some(body.effort.as_ref(), at);
                self.plan.set_some(body.plan.as_ref(), at);
                if let Some(activity) = &body.subagent {
                    let agent = Subagent {
                        agent_type: activity.agent_type.clone(),
                        running: activity.state == SubagentState::Started,
                    };
                    self.subagents
                        .entry(activity.agent_id.clone())
                        .or_default()
                        .set(agent, at);
                }
            }
            EventBody::TurnStarted(body) => {
                self.last_prompt_preview
                    .set_some(body.prompt_preview.as_ref(), at);
                self.title.set_some(body.title.as_ref(), at);
                self.permission_mode
                    .set_some(body.permission_mode.as_ref(), at);
                self.effort.set_some(body.effort.as_ref(), at);
            }
            EventBody::TurnFinished(body) => {
                self.last_message_preview
                    .set_some(body.last_message_preview.as_ref(), at);
            }
            EventBody::SessionEnded(body) => self.end_reason.set_some(body.reason.as_ref(), at),
            EventBody::ToolStarted(_)
            | EventBody::ToolFinished(_)
            | EventBody::AttentionRequested(_)
            | EventBody::AttentionResolved(_)
            | EventBody::TurnFailed(_) => {}
        }
    }
}

/// What an event that may close an attention is.
#[derive(Clone, Copy)]
enum Resolver<'a> {
    Tool(Option<&'a str>),
    Resolved(Option<&'a str>),
}

/// The newest keys applied per kind of state (module docs, "Ordering").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Clock {
    /// Newest status event of any kind.
    status: Option<OrderKey>,
    /// Newest turn start: `turn.started`, `turn.failed`, `session.started`, `session.ended`.
    turn_start: Option<OrderKey>,
    /// Newest turn boundary: the turn starts plus `turn.finished`.
    boundary: Option<OrderKey>,
    /// Newest event per tool call since the last boundary.
    calls: BTreeMap<String, OrderKey>,
}

impl Clock {
    fn older_than_status(&self, at: OrderKey) -> bool {
        self.status.is_some_and(|key| at < key)
    }

    fn older_than_call(&self, id: Option<&str>, at: OrderKey) -> bool {
        match id {
            None => self.older_than_status(at),
            Some(id) => {
                self.boundary.is_some_and(|key| at < key)
                    || self.calls.get(id).is_some_and(|key| at < *key)
            }
        }
    }

    fn older_than_turn_start(&self, at: OrderKey) -> bool {
        self.turn_start.is_some_and(|key| at < key)
    }

    fn record(&mut self, id: Option<&str>, at: OrderKey) {
        self.status = self.status.max(Some(at));
        if let Some(id) = id {
            let key = self.calls.entry(id.to_owned()).or_insert(at);
            *key = (*key).max(at);
        }
    }

    fn turn_start(&mut self, at: OrderKey) {
        self.turn_start = Some(at);
        self.turn_end(at);
    }

    fn turn_end(&mut self, at: OrderKey) {
        self.status = Some(at);
        self.boundary = Some(at);
        self.calls.clear();
    }
}

/// A session's current state, built by applying its events with [`super::reduce`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    key: SessionKey,
    status: Status,
    status_since: Timestamp,
    attention: Option<Attention>,
    error: Option<TurnError>,
    running_tool: Option<RunningTool>,
    first_event_at: Timestamp,
    last_event_at: Timestamp,
    facts: SessionFacts,
    ended: bool,
    turn_running: bool,
    clock: Clock,
}

impl SessionState {
    /// The session's key.
    #[must_use]
    pub const fn key(&self) -> &SessionKey {
        &self.key
    }

    /// The session's status.
    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }

    /// When the status last changed: the timestamp of the event that changed it.
    #[must_use]
    pub const fn status_since(&self) -> Timestamp {
        self.status_since
    }

    /// Why the session needs the user, while it is [`Status::NeedsYou`].
    #[must_use]
    pub const fn attention(&self) -> Option<&Attention> {
        self.attention.as_ref()
    }

    /// The error of the last turn, if it failed and nothing ran since.
    #[must_use]
    pub const fn error(&self) -> Option<&TurnError> {
        self.error.as_ref()
    }

    /// The tool call running now, if any.
    #[must_use]
    pub const fn running_tool(&self) -> Option<&RunningTool> {
        self.running_tool.as_ref()
    }

    /// The earliest timestamp among the events applied.
    #[must_use]
    pub const fn first_event_at(&self) -> Timestamp {
        self.first_event_at
    }

    /// The latest timestamp among the events applied.
    #[must_use]
    pub const fn last_event_at(&self) -> Timestamp {
        self.last_event_at
    }

    /// Facts the events carried.
    #[must_use]
    pub const fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    /// A session created by its first event (FR-9), before that event is applied.
    pub(super) fn new(event: &SessionEvent) -> Self {
        Self {
            key: event.session.clone(),
            status: Status::Idle,
            status_since: event.timestamp,
            attention: None,
            error: None,
            running_tool: None,
            first_event_at: event.timestamp,
            last_event_at: event.timestamp,
            facts: SessionFacts::default(),
            ended: false,
            turn_running: false,
            clock: Clock::default(),
        }
    }

    /// Applies one event. Events too old for a kind of state leave it unchanged.
    pub fn apply(&mut self, event: &SessionEvent) {
        debug_assert_eq!(event.session, self.key, "event applied to another session");
        let at = OrderKey::of(event);
        self.first_event_at = self.first_event_at.min(event.timestamp);
        self.last_event_at = self.last_event_at.max(event.timestamp);
        self.facts.apply(event, at);

        match &event.body {
            EventBody::SessionStarted(_) => {
                if !self.clock.older_than_status(at) {
                    self.clock.turn_start(at);
                    self.end_turn();
                    self.attention = None;
                    self.error = None;
                    self.ended = false;
                }
            }
            EventBody::SessionEnded(_) => {
                if !self.clock.older_than_status(at) {
                    self.clock.turn_start(at);
                    self.end_turn();
                    self.attention = None;
                    self.ended = true;
                }
            }
            EventBody::TurnStarted(_) => {
                if !self.clock.older_than_status(at) {
                    self.clock.turn_start(at);
                    self.running_tool = None;
                    self.attention = None;
                    self.start_activity();
                }
            }
            EventBody::TurnFinished(_) => {
                if !self.clock.older_than_status(at) {
                    self.clock.turn_end(at);
                    self.end_turn();
                    self.attention
                        .take_if(|attention| !attention.is_end_of_turn());
                    self.ended = false;
                }
            }
            EventBody::TurnFailed(body) => {
                if !self.clock.older_than_status(at) {
                    self.clock.turn_start(at);
                    self.end_turn();
                    self.attention = None;
                    self.error = Some(TurnError {
                        message: body.error.clone(),
                        at: event.timestamp,
                    });
                    self.ended = false;
                }
            }
            EventBody::ToolStarted(body) => self.tool_started(body, at),
            EventBody::ToolFinished(body) => {
                let id = body.tool_use_id.as_deref();
                if !self.clock.older_than_call(id, at) {
                    self.clock.record(id, at);
                    self.resolve(Resolver::Tool(id), at);
                    self.start_activity();
                    self.running_tool.take_if(|tool| {
                        at >= tool.key && same_call(tool.tool_use_id.as_deref(), id)
                    });
                }
            }
            EventBody::AttentionRequested(body) => self.attention_requested(body, at),
            EventBody::AttentionResolved(body) => {
                let id = body.tool_use_id.as_deref();
                if !self.clock.older_than_call(id, at) {
                    self.clock.record(id, at);
                    self.resolve(Resolver::Resolved(id), at);
                }
            }
            EventBody::SessionUpdated(_) => {}
        }

        self.refresh_status(event.timestamp);
    }

    fn tool_started(&mut self, body: &ToolStarted, at: OrderKey) {
        let id = body.tool_use_id.as_deref();
        if self.clock.older_than_call(id, at) {
            return;
        }
        self.clock.record(id, at);
        self.resolve(Resolver::Tool(id), at);
        self.start_activity();
        if self.running_tool.as_ref().is_none_or(|tool| at >= tool.key) {
            self.running_tool = Some(RunningTool {
                tool_use_id: body.tool_use_id.clone(),
                tool_name: body.tool_name.clone(),
                summary: body.summary.clone(),
                key: at,
            });
        }
    }

    fn attention_requested(&mut self, body: &AttentionRequested, at: OrderKey) {
        let id = body.tool_use_id.as_deref();
        let end_of_turn = is_end_of_turn(&body.request);
        let older = if end_of_turn {
            self.clock.older_than_turn_start(at)
        } else {
            self.clock.older_than_call(id, at)
        };
        if older {
            return;
        }
        self.clock.record(id, at);
        if !end_of_turn {
            self.start_activity();
        }
        if self.attention.as_ref().is_none_or(|open| at >= open.key) {
            self.attention = Some(Attention {
                request: body.request.clone(),
                tool_use_id: body.tool_use_id.clone(),
                key: at,
            });
        }
    }

    fn refresh_status(&mut self, at: Timestamp) {
        let status = if self.ended {
            Status::Ended
        } else if self.attention.is_some() {
            Status::NeedsYou
        } else if self.turn_running {
            Status::Working
        } else {
            Status::Idle
        };
        if status != self.status {
            self.status = status;
            self.status_since = at;
        }
    }

    /// A prompt or tool activity: the turn is running and the last error no longer applies.
    fn start_activity(&mut self) {
        self.turn_running = true;
        self.error = None;
        self.ended = false;
    }

    fn end_turn(&mut self) {
        self.turn_running = false;
        self.running_tool = None;
    }

    /// Closes the open attention if `resolver`, applied at `at`, settles it.
    fn resolve(&mut self, resolver: Resolver<'_>, at: OrderKey) {
        self.attention.take_if(|attention| {
            if attention.key >= at {
                return false;
            }
            match resolver {
                Resolver::Tool(id) => {
                    !attention.is_end_of_turn() && same_call(attention.tool_use_id.as_deref(), id)
                }
                Resolver::Resolved(id) => same_call(attention.tool_use_id.as_deref(), id),
            }
        });
    }
}

/// Whether two events belong to the same tool call. An event without an id matches any call.
fn same_call(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}
