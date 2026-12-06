//! Session state and how each event changes it. The rules are documented on the parent module.

use std::collections::BTreeMap;

use nakama_schema::limits::TOOL_FOLDERS;
use nakama_schema::{
    EventBody, EventKind, Plan, PlanChange, ReportingTool, SessionEvent, SessionKey, SubagentState,
    Timestamp,
};
use serde::{Deserialize, Serialize};

use super::is_end_of_turn;
use super::is_soft_end;
use super::order::{Fact, OrderKey, Seen, StartFact};
use crate::launcher::Launcher;
use crate::liveness::watchable_process;

mod attention;
pub(super) mod subagents;

pub use attention::{ASK_USER_QUESTION, Attention, UnremindedPermission};
use attention::{AgentMarks, Asked, Dialog, Signature, TurnEdge};
pub use subagents::{RunningSubagent, Subagents};

/// A session's status (spec: Data model and schema › Session status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// The error marker a failed turn leaves on an Idle session (FR-11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnError {
    /// The error, as the agent reported it.
    pub message: Option<String>,
    /// When the turn failed.
    pub at: Timestamp,
}

/// The tool call a session is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// A host app session that this session started (Claude Desktop's `start_session`), as the
/// starting call reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedSession {
    /// The title the session was started with.
    pub title: Option<String>,
}

/// The session that started this one, found through the host app's session ids: a session whose
/// call started the host session this one runs in ([`SessionFacts::child_sessions`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentLink {
    /// The starting session.
    pub key: SessionKey,
    /// The title the starting call gave this session.
    pub title: Option<String>,
}

/// What the store decided about a session's place in its host session, from every session that
/// reported the same host session id ([`SessionState::set_host_link`]). Not set by the session's
/// own events.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostLink {
    /// The session reported a host session id it only inherited: it runs nested inside another
    /// session's process (a `claude -p` or background job started from its shell), so the host
    /// session is not its own. Its host session id and host title are ignored.
    pub nested: bool,
    /// The session whose call started this session's host session, when this session is one of
    /// that host session's own and some session's call started it.
    pub parent: Option<ParentLink>,
}

/// Facts about a session that events carry. Each keeps the value from the newest event that
/// carried it, except the [`StartFact`]s, which stay where the session started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFacts {
    /// The tool whose hooks report the session (spec question Q28).
    pub tool: Fact<ReportingTool>,
    /// PID of the agent process.
    pub pid: Fact<u32>,
    /// The working directory, as of the newest event: it follows the shell's `cd`.
    pub cwd: Fact<String>,
    /// The project folder the session was started in (`CLAUDE_PROJECT_DIR`). Never follows `cd`.
    pub project_dir: StartFact<String>,
    /// The working directory where the session started: Home's grouping key when no producer
    /// sent a project folder (older helpers, other agents). Never follows `cd`.
    pub start_cwd: StartFact<String>,
    /// Every folder the session's events say it worked in, and those its current run worked in,
    /// in order: each event's working directory, and the folders a `tool.started` names
    /// ([`nakama_schema::ToolStarted::folders`]). A session whose project folder is in no
    /// repository is placed by the first one of its current run that is (PRD 07 FR-5, spec
    /// question Q83).
    pub cwds: Seen<String>,
    /// The session that started this one, as its producer reported it (`parent_session`).
    pub parent_session: Fact<SessionKey>,
    /// The host app's id for the session this one runs in (Claude Desktop's `local_<uuid>`). Stays
    /// where the session started, like the project folder: a session resumed in another host
    /// session moves with its new process.
    pub host_session_id: StartFact<String>,
    /// The host app's title for the session (Claude Desktop's generated or edited title), as of
    /// the newest event that carried one.
    pub host_title: Fact<String>,
    /// Every host session id an event carried, with the key of the oldest event that carried it.
    /// Kept after the session moves on, so the store can tell which session reported a host
    /// session id first ([`HostLink`]).
    pub host_reports: BTreeMap<String, OrderKey>,
    /// Host sessions this session started, by their host session id, each as of the newest call
    /// that reported it.
    pub child_sessions: BTreeMap<String, Fact<StartedSession>>,
    /// Why the newest `session.started` started the session (Claude Code: `startup`, `resume`,
    /// `clear`).
    pub start_source: Fact<String>,
    /// The session's place in its host session, and the parent linked through it. Set by the
    /// store, not by this session's own events ([`SessionState::set_host_link`]).
    pub host_link: HostLink,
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
    /// The agent's newest full plan; [`SessionFacts::current_plan`] applies the changes since.
    pub plan: Fact<Plan>,
    /// Changes to the plan's progress (Claude Desktop's `update_plan` with `advance`, `done` or
    /// `start`) not older than the newest full plan, by key.
    #[serde(default)]
    pub plan_changes: Vec<(OrderKey, PlanChange)>,
    /// The start of the last prompt.
    pub last_prompt_preview: Fact<String>,
    /// The start of the agent's last message.
    pub last_message_preview: Fact<String>,
    /// Why the session last ended.
    pub end_reason: Fact<String>,
    /// The session's sub-agents: which run, worked out with the session's boundaries
    /// ([`SessionState::running_subagents`]).
    #[serde(default)]
    pub subagents: Subagents,
}

/// How many plan changes are kept: those since the newest full plan.
const MAX_PLAN_CHANGES: usize = 64;

impl SessionFacts {
    /// The agent's current plan: its newest full plan with every change since applied in order
    /// (PRD 04 FR-9). The same whatever order the events arrived in.
    #[must_use]
    pub fn current_plan(&self) -> Option<Plan> {
        let base = self.plan.key();
        let plan = self.plan.get()?.clone();
        Some(
            self.plan_changes
                .iter()
                .filter(|(at, _)| Some(*at) > base)
                .fold(plan, |plan, (_, change)| change.apply(plan)),
        )
    }

    /// When the agent's current plan last changed: its newest full plan or a change since.
    #[must_use]
    pub fn plan_updated_at(&self) -> Option<Timestamp> {
        let base = self.plan.key()?;
        let changed = self
            .plan_changes
            .iter()
            .map(|(at, _)| *at)
            .filter(|at| *at > base)
            .max();
        Some(changed.unwrap_or(base).timestamp())
    }

    /// Records a change to the plan's progress, unless the newest full plan is newer.
    fn change_plan(&mut self, change: &PlanChange, at: OrderKey) {
        let order = |(key, change): &(OrderKey, PlanChange)| {
            (*key, change.advance, change.done.clone(), change.start)
        };
        let entry = (at, change.clone());
        if let Err(index) = self
            .plan_changes
            .binary_search_by(|other| order(other).cmp(&order(&entry)))
        {
            self.plan_changes.insert(index, entry);
        }
    }

    /// Drops the plan changes a newer full plan replaced, and the oldest beyond the cap.
    fn forget_old_plan_changes(&mut self) {
        if let Some(base) = self.plan.key() {
            self.plan_changes.retain(|(at, _)| *at > base);
        }
        let excess = self.plan_changes.len().saturating_sub(MAX_PLAN_CHANGES);
        self.plan_changes.drain(..excess);
    }

    fn apply(&mut self, event: &SessionEvent, at: OrderKey) {
        self.tool.set(event.tool.clone(), at);
        self.pid.set_some(event.pid.as_ref(), at);
        self.cwd.set_some(event.cwd.as_ref(), at);
        let starts_session = matches!(event.body, EventBody::SessionStarted(_));
        self.project_dir
            .set_some(event.project_dir.as_ref(), at, starts_session);
        self.start_cwd
            .set_some(event.cwd.as_ref(), at, starts_session);
        self.cwds.add(event.cwd.as_ref(), at, starts_session);
        if let EventBody::ToolStarted(body) = &event.body {
            // A producer that sends more than the schema's cap gets the first ones read.
            for folder in body.folders.iter().take(TOOL_FOLDERS) {
                self.cwds.add(Some(folder), at, false);
            }
        }
        self.parent_session
            .set_some(event.parent_session.as_ref(), at);
        // A blank value from any producer reads as none, so it never hides a real one.
        self.host_session_id.set_some(
            non_blank(event.host_session_id.as_ref()),
            at,
            starts_session,
        );
        self.host_title
            .set_some(non_blank(event.host_title.as_ref()), at);
        if let Some(host) = non_blank(event.host_session_id.as_ref()) {
            let first = self.host_reports.entry(host.clone()).or_insert(at);
            *first = (*first).min(at);
        }
        self.inbox_socket.set_some(event.inbox_socket.as_ref(), at);
        self.subagents.apply(event, at);

        match &event.body {
            EventBody::SessionStarted(body) => {
                self.title.set_some(body.title.as_ref(), at);
                self.start_source
                    .set_some(non_blank(body.source.as_ref()), at);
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
                if let Some(change) = &body.plan_change {
                    self.change_plan(change, at);
                }
                self.forget_old_plan_changes();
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
            EventBody::ToolFinished(body) => {
                if let Some(child) = &body.child_session {
                    self.child_sessions
                        .entry(child.host_session_id.clone())
                        .or_default()
                        .set(
                            StartedSession {
                                title: child.title.clone(),
                            },
                            at,
                        );
                }
            }
            EventBody::ToolStarted(_)
            | EventBody::AttentionRequested(_)
            | EventBody::AttentionResolved(_)
            | EventBody::TurnFailed(_) => {}
        }
    }
}

/// `value` unless it is blank.
fn non_blank(value: Option<&String>) -> Option<&String> {
    value.filter(|value| !value.trim().is_empty())
}

/// Raises `slot` to `at` if `at` is newer.
/// How many processes' newest events a session keeps ([`Marks::processes`]): a process per
/// resume, so a handful covers any session; only the newest matter.
const MAX_PROCESSES: usize = 8;

/// The process a `session.ended` ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EndedProcess {
    /// Not named by a process liveness can watch, and not a process exit: no other process's
    /// event revives the session.
    #[default]
    Unnamed,
    /// The end's own process: a hook's end, or liveness's for the process that exited.
    Pid(u32),
    /// A process exit that did not name its process (liveness wrote these before they carried the
    /// PID): any process's newer event revives the session, and liveness then checks that
    /// process, ending the session again if it is gone.
    Exited,
}

impl EndedProcess {
    fn of(pid: Option<u32>, reason: Option<&str>) -> Self {
        match (pid, reason) {
            (Some(pid), _) => Self::Pid(pid),
            (None, Some(crate::liveness::PROCESS_EXITED_REASON)) => Self::Exited,
            (None, _) => Self::Unnamed,
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `skip_serializing_if` passes a reference"
    )]
    const fn is_unnamed(&self) -> bool {
        matches!(self, Self::Unnamed)
    }

    /// Whether an event of process `pid` comes from another process than the ended one.
    const fn is_not(self, pid: u32) -> bool {
        match self {
            Self::Unnamed => false,
            Self::Pid(ended) => ended != pid,
            Self::Exited => true,
        }
    }
}

fn bump(slot: &mut Option<OrderKey>, at: OrderKey) {
    *slot = (*slot).max(Some(at));
}

/// The newest keys of one tool call's events, the sub-agent that made it, and what ties a request
/// that cannot name the call to it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Call {
    started: Option<OrderKey>,
    finished: Option<OrderKey>,
    resolved: Option<OrderKey>,
    /// The newest of Nakama's own resolutions for a permission that got no reminder (HKH-9):
    /// it settles the call's wait only while no reminder joined it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answered: Option<OrderKey>,
    /// The sub-agent that made the call; `None` for the main agent.
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    signature: Option<Signature>,
    /// The nearest main-agent turn start or end before the call started, of every one seen while
    /// the call was kept: whether it ran in a `<task-notification>` turn. Recorded here, since
    /// the kept turns are trimmed ([`attention::MAX_TURNS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn_before: Option<(OrderKey, TurnEdge)>,
    /// The call started when the turns before it may already have been trimmed: what it
    /// recorded may miss its `<task-notification>` turn, so it never counts as the agent going
    /// on past a question.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    blind: bool,
}

/// `seen` with `edge` if `edge` is before `at` and nearer to it.
fn nearest_before(
    seen: Option<(OrderKey, TurnEdge)>,
    edge: (OrderKey, TurnEdge),
    at: Option<OrderKey>,
) -> Option<(OrderKey, TurnEdge)> {
    let seen = seen.filter(|seen| Some(seen.0) < at);
    if Some(edge.0) < at && seen.is_none_or(|seen| edge > seen) {
        Some(edge)
    } else {
        seen
    }
}

impl Call {
    /// Forgets keys older than `boundary`; whether the call is now empty.
    fn forget_before(&mut self, boundary: Option<OrderKey>) -> bool {
        let Some(boundary) = boundary else {
            return false;
        };
        for slot in [
            &mut self.started,
            &mut self.finished,
            &mut self.resolved,
            &mut self.answered,
        ] {
            slot.take_if(|key| *key < boundary);
        }
        if self.started.is_none() {
            self.turn_before = None;
        }
        self.signature.take_if(|signature| signature.at < boundary);
        self.started.is_none()
            && self.finished.is_none()
            && self.resolved.is_none()
            && self.answered.is_none()
            && self.signature.is_none()
    }

    /// The newest of its events.
    fn newest(&self) -> Option<OrderKey> {
        self.started
            .max(self.finished)
            .max(self.resolved)
            .max(self.answered)
            .max(self.signature.as_ref().map(|signature| signature.at))
    }

    /// Records the agent that made the call and what ties requests to it, when an event says.
    fn describe(
        &mut self,
        agent: Option<&String>,
        prompt_id: Option<&String>,
        tool_name: Option<&str>,
        digest: Option<&String>,
        at: OrderKey,
    ) {
        if agent.is_some() {
            self.agent = agent.cloned();
        }
        let (Some(tool_name), Some(digest)) = (tool_name, digest) else {
            return;
        };
        if self
            .signature
            .as_ref()
            .is_none_or(|signature| at < signature.at)
        {
            self.signature = Some(Signature {
                prompt_id: prompt_id.cloned(),
                tool_name: tool_name.to_owned(),
                digest: digest.clone(),
                at,
            });
        }
    }
}

/// The newest key applied for each kind of state (module docs, "Ordering"). Every event raises
/// the marks of its kind whenever it is newer, however late it arrives; the status, attention,
/// running tool and error marker are all derived from these marks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Marks {
    session_started: Option<OrderKey>,
    session_ended: Option<OrderKey>,
    turn_started: Option<OrderKey>,
    turn_finished: Option<OrderKey>,
    /// The newest `turn.failed`, with its error.
    turn_failed: Option<TurnError>,
    turn_failed_key: Option<OrderKey>,
    /// Newest event that means a turn is running: `turn.started`, `tool.*`, and
    /// `attention.requested` other than an end-of-turn question.
    activity: Option<OrderKey>,
    /// [`Marks::activity`] without `tool.finished`: the newest event that starts a turn, a call
    /// or a wait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opening: Option<OrderKey>,
    /// Newest `tool.finished`, of any call.
    tool_finished_any: Option<OrderKey>,
    /// Newest `tool.finished` without a `tool_use_id`.
    tool_finished_unknown: Option<OrderKey>,
    /// Newest `tool.*` of the main agent.
    #[serde(default)]
    main_tool: Option<OrderKey>,
    /// Newest `tool.*` of the main agent without a `tool_use_id`.
    #[serde(default)]
    main_tool_unknown: Option<OrderKey>,
    /// Newest `tool.started` of the main agent without a `tool_use_id`.
    #[serde(default)]
    main_tool_started_unknown: Option<OrderKey>,
    /// Newest `attention.resolved` that names no call and no dialog: it settles every wait of the
    /// main agent.
    resolved_unknown: Option<OrderKey>,
    /// Tool calls with an event that is not settled yet: the main agent's since the newest turn
    /// start ([`Marks::turn_start`]), a sub-agent's until it stops.
    calls: BTreeMap<String, Call>,
    /// The `attention.requested` events nothing settled for good yet, by key
    /// ([`attention`]).
    #[serde(default)]
    asked: Vec<Asked>,
    /// Sub-agents' newest events, by agent id.
    #[serde(default)]
    agents: BTreeMap<String, AgentMarks>,
    /// MCP dialogs' newest `attention.resolved`, by prompt and server.
    #[serde(default)]
    dialogs: Vec<Dialog>,
    /// The newest main-agent turn starts and ends, by key ([`attention::MAX_TURNS`]).
    #[serde(default)]
    turns: Vec<(OrderKey, TurnEdge)>,
    /// Newest `turn.started` from the user, not Claude Code's own `<task-notification>` (Q48).
    #[serde(default)]
    user_turn_started: Option<OrderKey>,
    /// The nearest main-agent turn start or end before [`Marks::main_tool_started_unknown`], as
    /// [`Call::turn_before`] keeps it for a named call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    main_tool_started_unknown_turn: Option<(OrderKey, TurnEdge)>,
    /// [`Call::blind`] for [`Marks::main_tool_started_unknown`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    main_tool_started_unknown_blind: bool,
    /// The newest `tool.started`, running or not.
    tool: Option<RunningTool>,
    /// The newest `session.ended` is soft, a stale end or an end for the ignore list
    /// ([`super::is_soft_end`]): newer activity revives the session.
    #[serde(default)]
    ended_soft: bool,
    /// The newest event other than `session.ended`.
    #[serde(default)]
    alive: Option<OrderKey>,
    /// The process the newest `session.ended` ended.
    #[serde(default, skip_serializing_if = "EndedProcess::is_unnamed")]
    ended_process: EndedProcess,
    /// Each process's newest event other than `session.ended`, by PID, for the processes liveness
    /// can watch ([`watchable_process`]): at most
    /// [`MAX_PROCESSES`], the newest. A newer one than the end from another process than the one
    /// it ended revives the session ([`Marks::resumed_elsewhere`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    processes: Vec<(u32, OrderKey)>,
    /// The PID of the session's launch and when its process started ([`Launch`]), as the store
    /// resolved it. A launch that started after the end it ended is another process holding the
    /// same PID ([`Marks::resumed_elsewhere`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launched: Option<(u32, Timestamp)>,
    /// The newest `turn.finished` that carried the agent's last message: when the agent last
    /// posted one (PRD 03 FR-18b).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<OrderKey>,
    /// The newest event that answers the agent's message: the user's prompt (not a
    /// `<task-notification>` turn), a session start or a session end (FR-18b, Q52). The same as
    /// those marks while every event is kept; kept on its own so a session rebuilt after its events
    /// were trimmed still knows, with [`Marks::message`] ([`SessionState::restore_unread`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answered: Option<OrderKey>,
}

impl Marks {
    /// Newest turn start: `session.started`, `session.ended`, `turn.started` or `turn.failed`.
    /// Everything older belongs to an earlier turn.
    fn turn_start(&self) -> Option<OrderKey> {
        self.session_started
            .max(self.session_ended)
            .max(self.turn_started)
            .max(self.turn_failed_key)
    }

    /// Newest `session.started` or `session.ended`: nothing of a process outlives it.
    fn session_boundary(&self) -> Option<OrderKey> {
        self.session_started.max(self.session_ended)
    }

    /// Newest start of a turn the user started: [`Marks::turn_start`] without the turns Claude
    /// Code starts itself to report finished background work (Q48). Those answer no question
    /// that ended the turn before.
    fn user_turn_start(&self) -> Option<OrderKey> {
        self.session_started
            .max(self.session_ended)
            .max(self.user_turn_started)
            .max(self.turn_failed_key)
    }

    /// Newest event that leaves the session Idle: `session.started`, `turn.finished` or
    /// `turn.failed`.
    /// The end counts too once another process revived the session: the turn of the process it
    /// ended died with it.
    fn turn_end(&self) -> Option<OrderKey> {
        let revived_from = self.session_ended.filter(|_| self.resumed_elsewhere());
        self.session_started
            .max(self.turn_finished)
            .max(self.turn_failed_key)
            .max(revived_from)
    }

    /// Ended while the newest `session.ended` is newer than the newest `session.started`, unless
    /// it was a stale end and an event since showed the session alive, or another process has
    /// sent an event since ([`Marks::resumed_elsewhere`]).
    fn ended(&self) -> bool {
        self.session_ended > self.session_started
            && !(self.ended_soft && self.alive > self.session_ended)
            && !self.resumed_elsewhere()
    }

    /// Whether a process other than the one the newest end ended sent an event after it: the
    /// session was resumed there, and its `session.started` never arrived (Nakama was not
    /// running, or the hook was lost). An end only says its own process is done.
    fn resumed_elsewhere(&self) -> bool {
        let Some(end) = self.session_ended else {
            return false;
        };
        let reused = |pid| {
            self.ended_process == EndedProcess::Pid(pid)
                && self
                    .launched
                    .is_some_and(|(launched, started)| launched == pid && started > end.timestamp())
        };
        self.processes
            .iter()
            .any(|&(pid, at)| at > end && (self.ended_process.is_not(pid) || reused(pid)))
    }

    /// Raises process `pid`'s newest event to `at`, keeping the [`MAX_PROCESSES`] newest.
    fn process_event(&mut self, pid: u32, at: OrderKey) {
        match self.processes.iter_mut().find(|(known, _)| *known == pid) {
            Some((_, newest)) => *newest = (*newest).max(at),
            None => self.processes.push((pid, at)),
        }
        if self.processes.len() > MAX_PROCESSES {
            self.processes
                .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            self.processes.truncate(MAX_PROCESSES);
        }
    }

    /// A turn is running: activity since the newest turn end. In a session another process
    /// revived, a finished call alone does not count: it can be the dead process's.
    fn running(&self) -> bool {
        let activity = if self.resumed_elsewhere() {
            self.opening
        } else {
            self.activity
        };
        activity > self.turn_end()
    }

    /// The agent's newest message, unless the user started a turn, or the session started or
    /// ended, since (FR-18b). A turn Claude Code started itself to report background work
    /// (`<task-notification>`, Q48) is not the user's prompt, so neither it nor its failure
    /// clears it (Q52).
    fn message_since_prompt(&self) -> Option<OrderKey> {
        let answered = self
            .answered
            .max(self.session_started)
            .max(self.session_ended)
            .max(self.user_turn_started);
        self.message.filter(|&message| Some(message) > answered)
    }

    fn call(&self, id: Option<&str>) -> Option<&Call> {
        id.and_then(|id| self.calls.get(id))
    }

    /// The newest tool call, unless it finished or its turn ended.
    fn running_tool(&self) -> Option<&RunningTool> {
        let tool = self.tool.as_ref()?;
        let newer = |mark: Option<OrderKey>| mark > Some(tool.key);
        let id = tool.tool_use_id.as_deref();
        let finished = match id {
            None => newer(self.tool_finished_any),
            Some(_) => {
                newer(self.tool_finished_unknown)
                    || newer(self.call(id).and_then(|call| call.finished))
            }
        };
        let closed = finished || newer(self.turn_start()) || newer(self.turn_finished);
        (!closed).then_some(tool)
    }

    /// The newest failure, while it is the newest turn end and nothing ran since.
    fn error(&self) -> Option<&TurnError> {
        let failed = self.turn_failed_key?;
        (Some(failed) == self.turn_end() && self.activity < Some(failed))
            .then_some(self.turn_failed.as_ref())
            .flatten()
    }

    fn status(&self) -> Status {
        if self.ended() {
            Status::Ended
        } else if !self.open_attentions().is_empty() {
            Status::NeedsYou
        } else if self.running() {
            Status::Working
        } else {
            Status::Idle
        }
    }

    fn call_mut(&mut self, id: &str) -> &mut Call {
        self.calls.entry(id.to_owned()).or_default()
    }

    fn apply(&mut self, event: &SessionEvent, at: OrderKey) {
        if !matches!(event.body, EventBody::SessionEnded(_)) {
            bump(&mut self.alive, at);
            if let Some(pid) = watchable_process(Some(&event.tool), event.pid) {
                self.process_event(pid, at);
            }
        }
        self.unread_marks(&event.body, at);
        match &event.body {
            EventBody::SessionStarted(_) => bump(&mut self.session_started, at),
            EventBody::SessionEnded(body) => self.session_ended(event, body, at),
            EventBody::TurnStarted(body) => {
                if body.task_notification {
                    self.turn_edge(TurnEdge::TaskNotification, at);
                } else {
                    self.turn_edge(TurnEdge::Prompt, at);
                    bump(&mut self.user_turn_started, at);
                }
                bump(&mut self.turn_started, at);
                bump(&mut self.activity, at);
                bump(&mut self.opening, at);
            }
            EventBody::TurnFinished(body) => {
                self.turn_edge(TurnEdge::End, at);
                bump(&mut self.turn_finished, at);
                for agent in body.background_subagents.iter().flatten() {
                    self.agent_mut(&agent.agent_id).background = true;
                }
            }
            EventBody::TurnFailed(body) => {
                self.turn_edge(TurnEdge::End, at);
                if Some(at) >= self.turn_failed_key {
                    self.turn_failed_key = Some(at);
                    self.turn_failed = Some(TurnError {
                        message: body.error.clone(),
                        at: event.timestamp,
                    });
                }
            }
            EventBody::ToolStarted(body) => self.tool_started(body, at),
            EventBody::ToolFinished(body) => {
                bump(&mut self.activity, at);
                bump(&mut self.tool_finished_any, at);
                if let Some(agent) = &body.background_agent {
                    self.agent_mut(agent).background = true;
                }
                self.tool_event(body.agent_id.as_deref(), body.tool_use_id.is_none(), at);
                match body.tool_use_id.as_deref() {
                    None => bump(&mut self.tool_finished_unknown, at),
                    Some(id) => {
                        let call = self.call_mut(id);
                        bump(&mut call.finished, at);
                        call.describe(body.agent_id.as_ref(), None, None, None, at);
                    }
                }
            }
            EventBody::AttentionRequested(body) => {
                if !is_end_of_turn(&body.request) {
                    bump(&mut self.activity, at);
                    bump(&mut self.opening, at);
                }
                if let Some(id) = body.tool_use_id.as_deref() {
                    self.call_mut(id).describe(
                        body.agent_id.as_ref(),
                        body.prompt_id.as_ref(),
                        attention::tool_name(&body.request),
                        body.input_digest.as_ref(),
                        at,
                    );
                }
                self.ask(body, at);
            }
            EventBody::AttentionResolved(body) => {
                match (body.tool_use_id.as_deref(), body.mcp_server.as_deref()) {
                    (Some(id), _) if body.no_reminder => {
                        bump(&mut self.call_mut(id).answered, at);
                    }
                    // Only a call's wait can be answered this way.
                    (None, _) if body.no_reminder => {}
                    (Some(id), _) => bump(&mut self.call_mut(id).resolved, at),
                    (None, Some(server)) => {
                        self.resolve_dialog(body.prompt_id.as_ref(), server, at);
                    }
                    (None, None) => bump(&mut self.resolved_unknown, at),
                }
            }
            EventBody::SessionUpdated(body) => {
                if let Some(activity) = &body.subagent
                    && activity.state == SubagentState::Stopped
                {
                    bump(&mut self.agent_mut(&activity.agent_id).stopped, at);
                }
            }
        }

        // Anything a turn start or a sub-agent stopping settled is dropped, so tool calls and
        // requests only need what is still open.
        self.forget_settled();
    }

    /// Raises the marks Unread is judged by (FR-18b): the agent's newest message, and the newest
    /// event that answers one.
    fn unread_marks(&mut self, body: &EventBody, at: OrderKey) {
        match body {
            EventBody::SessionStarted(_) | EventBody::SessionEnded(_) => {
                bump(&mut self.answered, at);
            }
            EventBody::TurnStarted(body) if !body.task_notification => {
                bump(&mut self.answered, at);
            }
            EventBody::TurnFinished(body)
                if non_blank(body.last_message_preview.as_ref()).is_some() =>
            {
                bump(&mut self.message, at);
            }
            _ => {}
        }
    }

    /// Applies a `tool.started`: activity, its call, and the newest call.
    /// Records a `session.ended`: whether it is soft, and the process it ended, when it is the
    /// newest.
    fn session_ended(
        &mut self,
        event: &SessionEvent,
        body: &nakama_schema::SessionEnded,
        at: OrderKey,
    ) {
        if Some(at) >= self.session_ended {
            self.ended_soft = is_soft_end(body.reason.as_deref());
            self.ended_process = EndedProcess::of(
                watchable_process(Some(&event.tool), event.pid),
                body.reason.as_deref(),
            );
        }
        bump(&mut self.session_ended, at);
    }

    fn tool_started(&mut self, body: &nakama_schema::ToolStarted, at: OrderKey) {
        bump(&mut self.activity, at);
        bump(&mut self.opening, at);
        self.tool_event(body.agent_id.as_deref(), body.tool_use_id.is_none(), at);
        let turns = self.turns.clone();
        if body.agent_id.is_none() && body.tool_use_id.is_none() {
            if self
                .main_tool_started_unknown
                .is_none_or(|newest| at > newest)
            {
                self.main_tool_started_unknown_blind = self.turns_trimmed_before(at);
            }
            bump(&mut self.main_tool_started_unknown, at);
            for edge in &turns {
                self.main_tool_started_unknown_turn = nearest_before(
                    self.main_tool_started_unknown_turn,
                    *edge,
                    self.main_tool_started_unknown,
                );
            }
        }
        if let Some(id) = body.tool_use_id.as_deref() {
            let blind = self.turns_trimmed_before(at);
            let call = self.call_mut(id);
            if call.started.is_none_or(|started| at > started) {
                call.blind = blind;
            }
            bump(&mut call.started, at);
            for edge in &turns {
                call.turn_before = nearest_before(call.turn_before, *edge, call.started);
            }
            call.describe(
                body.agent_id.as_ref(),
                body.prompt_id.as_ref(),
                Some(&body.tool_name),
                body.input_digest.as_ref(),
                at,
            );
        }
        if self.tool.as_ref().is_none_or(|tool| at >= tool.key) {
            self.tool = Some(RunningTool {
                tool_use_id: body.tool_use_id.clone(),
                tool_name: body.tool_name.clone(),
                summary: body.summary.clone(),
                key: at,
            });
        }
    }

    /// Raises the marks a tool event of `agent` (`None` for the main agent) raises.
    fn tool_event(&mut self, agent: Option<&str>, unknown_call: bool, at: OrderKey) {
        match agent {
            None => {
                bump(&mut self.main_tool, at);
                if unknown_call {
                    bump(&mut self.main_tool_unknown, at);
                }
            }
            Some(agent) => bump(&mut self.agent_mut(agent).tool, at),
        }
    }
}

/// The facts a session keeps when the events that set them are deleted (spec question Q32): the
/// plain columns of its `sessions` row, which do not change with the reducer's serde form.
///
/// A rebuild starts a session whose oldest events were deleted from its base
/// ([`SessionState::from_base`]) and replays its kept events on top. Each fact is given the key of
/// the session's first event, so any kept event that carries a newer value replaces it, as it
/// would have replaced the deleted one; the project folder, starting working directory and host
/// session count as set by a `session.started`, so only a kept `session.started` moves them. The
/// host session reports and the folders worked in keep their own keys. Status is not kept, except
/// Ended: a session active within the event window still has its latest turn, and one silent for
/// longer reads Idle until its next event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBase {
    /// The session's key.
    pub key: SessionKey,
    /// The earliest event's timestamp: when the session started.
    pub first_event_at: Timestamp,
    /// The latest event's timestamp.
    pub last_event_at: Timestamp,
    /// The newest event's kind.
    pub last_event_kind: EventKind,
    /// When the session ended, while it is Ended.
    pub ended_at: Option<Timestamp>,
    /// Why it ended, while it is Ended and the agent gave a reason.
    pub end_reason: Option<String>,
    /// The tool whose hooks report the session.
    pub tool: Option<ReportingTool>,
    /// The agent process's PID.
    pub pid: Option<u32>,
    /// The agent's reported (custom) title.
    pub title: Option<String>,
    /// The host app's title.
    pub host_title: Option<String>,
    /// The working directory as of the newest event.
    pub cwd: Option<String>,
    /// The project folder the session was started in.
    pub project_dir: Option<String>,
    /// The working directory where the session started.
    pub start_cwd: Option<String>,
    /// The host app's session id the session reports as its own.
    pub host_session_id: Option<String>,
    /// Why the newest `session.started` started the session.
    pub start_source: Option<String>,
    /// The session that started this one, as its producer reported it.
    pub parent_session: Option<SessionKey>,
    /// Path of the transcript file.
    pub transcript_path: Option<String>,
    /// Path of the session's inbox socket.
    pub inbox_socket: Option<String>,
    /// The agent's permission mode.
    pub permission_mode: Option<String>,
    /// The agent's reasoning effort.
    pub effort: Option<String>,
    /// The start of the last prompt.
    pub last_prompt_preview: Option<String>,
    /// The start of the agent's last message.
    pub last_message_preview: Option<String>,
    /// Host sessions this session started, so the sessions they hold stay linked to it.
    pub child_sessions: Vec<BaseChild>,
    /// Every host session id the session reported, with the key of the first event that did:
    /// which host session it owns ([`SessionState::first_reported`]).
    pub host_reports: Vec<(String, OrderKey)>,
    /// The folders the session worked in ([`SessionFacts::cwds`]): where Home places a Claude
    /// Desktop session.
    pub cwds: Vec<BaseFolder>,
}

/// A folder a session worked in, as its [`SessionBase`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseFolder {
    /// The folder.
    pub folder: String,
    /// The newest event that carried it.
    pub last: OrderKey,
    /// The first event of the current run that carried it, when the run did.
    pub in_run: Option<OrderKey>,
}

/// A host session a session started, as its [`SessionBase`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseChild {
    /// The started host session's id.
    pub host_session_id: String,
    /// The title the starting call gave it.
    pub title: Option<String>,
    /// When the starting call finished.
    pub at: Timestamp,
}

/// A session's current state, built by applying its events with [`super::reduce`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    key: SessionKey,
    status: Status,
    status_since: Timestamp,
    first_event_at: Timestamp,
    last_event_at: Timestamp,
    /// The key and kind of the newest event applied.
    last_event: (OrderKey, EventKind),
    facts: SessionFacts,
    marks: Marks,
    /// The app that launched the session, as the store resolved it from the agent's process
    /// ([`Launch`]). Not set by events: kept with the stored session, and carried over when the
    /// store rebuilds it from its events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<Launch>,
    /// When the user last saw the session (PRD 03 FR-18b): opened its conversation in Nakama or
    /// marked it read ([`SessionState::mark_seen`]). Not set by events: kept with the stored
    /// session, and carried over when the store rebuilds it from its events, like the launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seen: Option<Timestamp>,
}

/// The launching app of a session's process (PRD 03 FR-17), as the store resolved it when it first
/// saw the process: by its PID, so it is resolved once per process, and again only when a
/// `session.started` reports another one (a resume elsewhere).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    /// The agent process it was resolved for.
    pub pid: u32,
    /// The launching app; `None` when the process was gone or nothing in its ancestry is known.
    pub launcher: Option<Launcher>,
    /// When the process started, so liveness can tell after a restart whether the PID still
    /// belongs to it (PRD 03 FR-15, `crate::liveness`). `None` when the process was gone, or was
    /// stored before Nakama recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Timestamp>,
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

    /// When the status last changed: the timestamp of the event that changed it. This one
    /// depends on the order events arrived in.
    #[must_use]
    pub const fn status_since(&self) -> Timestamp {
        self.status_since
    }

    /// Why the session needs the user: the wait it has waited on longest. `Some` exactly while it
    /// is [`Status::NeedsYou`].
    #[must_use]
    pub fn attention(&self) -> Option<Attention> {
        self.attentions().into_iter().next()
    }

    /// Every wait the session needs the user for, oldest first: at most one per agent (the main
    /// agent and each sub-agent). Empty unless it is [`Status::NeedsYou`].
    #[must_use]
    pub fn attentions(&self) -> Vec<Attention> {
        if self.status == Status::NeedsYou {
            self.marks.open_attentions()
        } else {
            Vec::new()
        }
    }

    /// The open permission waits that no reminder joined, each tied to its call: those the
    /// backend closes once their reminder is overdue (HKH-9, [`crate::answered`]). Empty unless
    /// it is [`Status::NeedsYou`].
    #[must_use]
    pub fn unreminded_permissions(&self) -> Vec<UnremindedPermission> {
        if self.status == Status::NeedsYou {
            self.marks.unreminded_permissions()
        } else {
            Vec::new()
        }
    }

    /// The error of the last turn, if it failed and nothing ran since (FR-11).
    #[must_use]
    pub fn error(&self) -> Option<&TurnError> {
        if self.status == Status::Ended {
            None
        } else {
            self.marks.error()
        }
    }

    /// When the agent last posted a message: the newest `turn.finished` that carried one,
    /// whatever happened since.
    #[must_use]
    pub fn last_message_at(&self) -> Option<Timestamp> {
        self.marks.message.map(OrderKey::timestamp)
    }

    /// When the user last saw the session ([`SessionState::mark_seen`]); `None` if never.
    #[must_use]
    pub const fn seen_at(&self) -> Option<Timestamp> {
        self.seen
    }

    /// Whether the session is Unread (PRD 03 FR-18b, spec question Q29): it is Idle, and its
    /// newest turn finished with a message after the user last saw it, with no prompt from the
    /// user (or session start or end) since. A presentation state layered on Idle: never set while
    /// the session needs the user, works or has ended, and never part of the menu bar badge.
    ///
    /// The message is judged by the newest `turn.finished` that carried one, so it does not
    /// depend on the order events arrive in; when the user saw it is not an event.
    #[must_use]
    pub fn unread(&self) -> bool {
        self.status == Status::Idle
            && self
                .marks
                .message_since_prompt()
                .is_some_and(|message| self.seen.is_none_or(|seen| message.timestamp() > seen))
    }

    /// Restores, from the stored state, when the agent last posted a message (`message`, the key
    /// of the `turn.finished` that carried it) and the newest event that answered one
    /// (`answered`: the user's prompt, a session start or end), when the events that set them were
    /// deleted: the base keeps the message's preview, not when it came
    /// ([`SessionState::from_base`]). Each is kept only if newer, so the session reads Unread as
    /// it did before the trim.
    pub fn restore_unread(&mut self, message: Option<OrderKey>, answered: Option<OrderKey>) {
        for (slot, at) in [
            (&mut self.marks.message, message),
            (&mut self.marks.answered, answered),
        ] {
            if let Some(at) = at {
                bump(slot, at);
            }
        }
    }

    /// Records that the user saw the session at `at`: opened its conversation in Nakama or marked
    /// it read. Only ever moves forward. Whether it changed the state.
    pub fn mark_seen(&mut self, at: Timestamp) -> bool {
        if self.seen.is_some_and(|seen| seen >= at) {
            return false;
        }
        self.seen = Some(at);
        true
    }

    /// The newest tool call, while it runs.
    #[must_use]
    pub fn running_tool(&self) -> Option<&RunningTool> {
        if self.status == Status::Ended {
            None
        } else {
            self.marks.running_tool()
        }
    }

    /// The sub-agents running, by id: started and not stopped since, in the session's current
    /// run, and listed by the newest turn end that listed background sub-agents if they started
    /// before it (spec question Q48). Empty on an Ended session.
    #[must_use]
    pub fn running_subagents(&self) -> Vec<RunningSubagent> {
        if self.status == Status::Ended {
            Vec::new()
        } else {
            self.facts.subagents.running()
        }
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

    /// The kind of the newest event applied: the one with the greatest [`OrderKey`], so it
    /// does not depend on the order events arrived in.
    #[must_use]
    pub const fn last_event_kind(&self) -> EventKind {
        self.last_event.1
    }

    /// The newest event's order key (timestamp, then hook precedence): of two states of one
    /// session, the one with the greater key has seen the newer event.
    #[must_use]
    pub const fn last_event_key(&self) -> OrderKey {
        self.last_event.0
    }

    /// The newest `session.started`: where the current run of the session (its process, or the
    /// latest resume) begins. `None` when none was seen.
    #[must_use]
    pub const fn run_started(&self) -> Option<OrderKey> {
        self.marks.session_started
    }

    /// Facts the events carried.
    #[must_use]
    pub const fn facts(&self) -> &SessionFacts {
        &self.facts
    }

    /// The session's title: the title the agent reported (Claude Code's custom title, from
    /// `--name` or `/rename`), else the host app's title (unless the session is nested in another
    /// session's process, [`HostLink::nested`]), else the title the starting call gave it. `None`
    /// when there is none of these; Home then falls back to the latest prompt.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        let link = &self.facts.host_link;
        let host_title = self.facts.host_title.get().filter(|_| !link.nested);
        let parent_title = link
            .parent
            .as_ref()
            .and_then(|parent| parent.title.as_ref());
        [self.facts.title.get(), host_title, parent_title]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .find(|title| !title.trim().is_empty())
    }

    /// The host session id the session reports as its own (sticky, like the project folder).
    #[must_use]
    pub fn host_session_id(&self) -> Option<&str> {
        self.facts.host_session_id.get().map(String::as_str)
    }

    /// When the session first reported `host`: the key of the oldest event that carried it, even
    /// if the session has since moved to another host session.
    #[must_use]
    pub fn first_reported(&self, host: &str) -> Option<OrderKey> {
        self.facts.host_reports.get(host).copied()
    }

    /// Why the newest `session.started` started the session, if one reported it.
    #[must_use]
    pub fn start_source(&self) -> Option<&str> {
        self.facts.start_source.get().map(String::as_str)
    }

    /// The session that started this one: the one linked through host session ids, else the one
    /// its producer reported.
    #[must_use]
    pub fn parent(&self) -> Option<&SessionKey> {
        self.facts
            .host_link
            .parent
            .as_ref()
            .map(|parent| &parent.key)
            .or_else(|| self.facts.parent_session.get())
    }

    /// Replaces what the store decided about the session's host session. A link to the session
    /// itself is dropped. Whether the state changed.
    pub fn set_host_link(&mut self, mut link: HostLink) -> bool {
        link.parent.take_if(|parent| parent.key == self.key);
        let changed = self.facts.host_link != link;
        self.facts.host_link = link;
        changed
    }

    /// The app that launched the session, when it is known.
    #[must_use]
    pub fn launcher(&self) -> Option<&Launcher> {
        self.launch.as_ref()?.launcher.as_ref()
    }

    /// The launching app as the store resolved it, and for which process.
    #[must_use]
    pub const fn launch(&self) -> Option<&Launch> {
        self.launch.as_ref()
    }

    /// Records the launching app the store resolved for the session's process. A launch for a
    /// process that took over an ended process's PID after the end revives the session, as another
    /// PID's event would.
    pub fn set_launch(&mut self, launch: Option<Launch>) {
        self.marks.launched = launch
            .as_ref()
            .and_then(|launch| Some((launch.pid, launch.started?)));
        self.launch = launch;
        let status = self.marks.status();
        if status != self.status {
            self.status = status;
            self.status_since = self.last_event_at;
        }
    }

    /// The facts this session keeps when its events are deleted (spec question Q32).
    #[must_use]
    pub fn base(&self) -> SessionBase {
        let facts = &self.facts;
        let ended = self
            .marks
            .ended()
            .then_some(self.marks.session_ended)
            .flatten();
        SessionBase {
            key: self.key.clone(),
            first_event_at: self.first_event_at,
            last_event_at: self.last_event_at,
            last_event_kind: self.last_event.1,
            ended_at: ended.map(OrderKey::timestamp),
            end_reason: ended.and(facts.end_reason.get().cloned()),
            tool: facts.tool.get().cloned(),
            pid: facts.pid.get().copied(),
            title: facts.title.get().cloned(),
            host_title: facts.host_title.get().cloned(),
            cwd: facts.cwd.get().cloned(),
            project_dir: facts.project_dir.get().cloned(),
            start_cwd: facts.start_cwd.get().cloned(),
            host_session_id: facts.host_session_id.get().cloned(),
            start_source: facts.start_source.get().cloned(),
            parent_session: facts.parent_session.get().cloned(),
            transcript_path: facts.transcript_path.get().cloned(),
            inbox_socket: facts.inbox_socket.get().cloned(),
            permission_mode: facts.permission_mode.get().cloned(),
            effort: facts.effort.get().cloned(),
            last_prompt_preview: facts.last_prompt_preview.get().cloned(),
            last_message_preview: facts.last_message_preview.get().cloned(),
            host_reports: facts
                .host_reports
                .iter()
                .map(|(host, at)| (host.clone(), *at))
                .collect(),
            cwds: facts
                .cwds
                .sightings()
                .map(|(folder, last, in_run)| BaseFolder {
                    folder: folder.clone(),
                    last,
                    in_run,
                })
                .collect(),
            child_sessions: facts
                .child_sessions
                .iter()
                .filter_map(|(host, fact)| {
                    Some(BaseChild {
                        host_session_id: host.clone(),
                        title: fact.get()?.title.clone(),
                        at: fact.key()?.timestamp(),
                    })
                })
                .collect(),
        }
    }

    /// A session as its [`SessionBase`] keeps it, for kept events to be applied on top (see
    /// [`SessionBase`]).
    #[must_use]
    pub fn from_base(base: &SessionBase) -> Self {
        let start = OrderKey::new(base.first_event_at, EventKind::SessionStarted);
        let mut facts = SessionFacts::default();
        facts.tool.set_some(base.tool.as_ref(), start);
        facts.pid.set_some(base.pid.as_ref(), start);
        facts.cwd.set_some(base.cwd.as_ref(), start);
        facts
            .project_dir
            .set_some(base.project_dir.as_ref(), start, true);
        facts
            .start_cwd
            .set_some(base.start_cwd.as_ref(), start, true);
        facts
            .host_session_id
            .set_some(base.host_session_id.as_ref(), start, true);
        if let Some(host) = &base.host_session_id {
            facts.host_reports.insert(host.clone(), start);
        }
        for (host, at) in &base.host_reports {
            facts.host_reports.insert(host.clone(), *at);
        }
        for folder in &base.cwds {
            facts
                .cwds
                .seed(folder.folder.clone(), folder.last, folder.in_run);
        }
        facts
            .inbox_socket
            .set_some(base.inbox_socket.as_ref(), start);
        facts
            .permission_mode
            .set_some(base.permission_mode.as_ref(), start);
        facts.effort.set_some(base.effort.as_ref(), start);
        facts
            .last_prompt_preview
            .set_some(base.last_prompt_preview.as_ref(), start);
        facts
            .last_message_preview
            .set_some(base.last_message_preview.as_ref(), start);
        facts.host_title.set_some(base.host_title.as_ref(), start);
        facts
            .start_source
            .set_some(base.start_source.as_ref(), start);
        facts
            .parent_session
            .set_some(base.parent_session.as_ref(), start);
        facts.title.set_some(base.title.as_ref(), start);
        facts
            .transcript_path
            .set_some(base.transcript_path.as_ref(), start);
        for child in &base.child_sessions {
            facts
                .child_sessions
                .entry(child.host_session_id.clone())
                .or_default()
                .set(
                    StartedSession {
                        title: child.title.clone(),
                    },
                    OrderKey::new(child.at, EventKind::ToolFinished),
                );
        }
        let mut marks = Marks::default();
        if let Some(ended_at) = base.ended_at {
            let ended = OrderKey::new(ended_at, EventKind::SessionEnded);
            marks.session_ended = Some(ended);
            marks.ended_soft = is_soft_end(base.end_reason.as_deref());
            facts.end_reason.set_some(base.end_reason.as_ref(), ended);
        }
        Self {
            key: base.key.clone(),
            status: marks.status(),
            status_since: base.ended_at.unwrap_or(base.last_event_at),
            first_event_at: base.first_event_at,
            last_event_at: base.last_event_at,
            last_event: (
                OrderKey::new(base.last_event_at, base.last_event_kind),
                base.last_event_kind,
            ),
            facts,
            marks,
            launch: None,
            seen: None,
        }
    }

    /// A session created by its first event (FR-9), before that event is applied.
    pub(super) fn new(event: &SessionEvent) -> Self {
        Self {
            key: event.session.clone(),
            status: Status::Idle,
            status_since: event.timestamp,
            first_event_at: event.timestamp,
            last_event_at: event.timestamp,
            last_event: (OrderKey::of(event), event.body.event_kind()),
            facts: SessionFacts::default(),
            marks: Marks::default(),
            launch: None,
            seen: None,
        }
    }

    /// Applies one event. A late event still raises the marks it is newer than, and changes
    /// nothing a newer event already settled.
    pub fn apply(&mut self, event: &SessionEvent) {
        debug_assert_eq!(event.session, self.key, "event applied to another session");
        let at = OrderKey::of(event);
        self.first_event_at = self.first_event_at.min(event.timestamp);
        self.last_event_at = self.last_event_at.max(event.timestamp);
        if at >= self.last_event.0 {
            self.last_event = (at, event.body.event_kind());
        }
        self.facts.apply(event, at);
        self.marks.apply(event, at);
        self.facts
            .subagents
            .forget_before(self.marks.session_boundary());

        let status = self.marks.status();
        if status != self.status {
            self.status = status;
            self.status_since = event.timestamp;
        }
    }
}
