//! Open attentions: which waits a session's `attention.requested` events describe, and which of
//! them nothing has settled yet (PRD 03 FR-13, spec questions Q4, Q7 and Q48).
//!
//! Every request is kept until something settles it whatever call it turns out to belong to, and
//! the attentions are worked out from what is kept each time they are needed, never while events
//! arrive. So a request that arrives before the `tool.started` of its call is tied to the call
//! once that arrives, and the result does not depend on the order events arrive in.
//!
//! # One attention per wait
//!
//! Requests are grouped by the wait they describe:
//!
//! - a request that names its call (`tool_use_id`) belongs to that call;
//! - one that does not (Claude Code's `PermissionRequest`) belongs to the newest call of the same
//!   prompt, agent, tool and input digest that started before it and had not finished by then,
//!   else to the first such call that started after it, within a few seconds
//!   ([`LOOK_AHEAD_MICROS`]): `PreToolUse` runs async, so its helper can be stamped after the
//!   request's, but a call much later is another one (the request's own `PreToolUse` was lost);
//! - an MCP dialog belongs to its prompt and server;
//! - a peer message held for approval (Q86) belongs to the held messages of its prompt. It is
//!   no permission: no reminder joins it, and it never closes another wait as a newer one would;
//! - a reminder (`Notification` `permission_prompt`) belongs to the wait of the newest other
//!   request of its prompt that came before it, and adds nothing to it, unless that wait had
//!   already closed (its call finished, or a newer wait of its agent). Then, or with none, it is
//!   a wait of its own;
//! - anything else is a wait of its own prompt, agent, tool and digest.
//!
//! A wait is asked by its oldest request, and waits since then. An end-of-turn question (Claude
//! Desktop's `wrap_up`, PRD 04 FR-8) waits only once a newer `turn.finished` came: it is asked
//! about 1.4 s before the turn ends, and a turn stopped without `Stop` never shows it.
//!
//! # Closing (Q7, Q48)
//!
//! A wait is closed by an event newer than its newest request:
//!
//! - a session start or end;
//! - its call finishing (never its own `tool.started`, which can be stamped after the request),
//!   its call's `attention.resolved`, or its dialog's. Nakama's own `attention.resolved` for a
//!   permission that got no reminder (`no_reminder`, HKH-9) closes it only while no reminder
//!   joined it, whenever that reminder arrives;
//! - a newer wait of the same agent: an agent asks for one thing at a time (HKH-P1b). A held
//!   message is not the agent asking, so it closes no other wait, though a newer wait closes it;
//! - for the main agent: a new prompt, a failed turn, or an `attention.resolved` that names no
//!   call and no dialog; unless it is an end-of-turn question, a
//!   turn end, and a newer event of its call (any tool event of the main agent when it has no
//!   call); an end-of-turn question also closes when the main agent starts another call;
//! - for a sub-agent, which can still wait after the main agent's turn ended: that sub-agent
//!   stopping, or starting another call (it asks one call at a time), or any tool event of it
//!   when the wait has no call; and the next main-agent prompt when the wait was asked inside a
//!   main turn with no turn end since (a foreground sub-agent blocks its turn, and Esc at its
//!   prompt fires no hook). A wait asked after the main turn ended (a background sub-agent, Q48),
//!   or followed by one, stays open across the main agent's prompts and turn ends. So does any
//!   wait of a sub-agent known to run in the background (its `Agent` call answered
//!   `async_launched`, or a turn end listed it): a prompt the user types while the main turn
//!   runs fires `UserPromptSubmit` too, and must not close it.

use std::collections::BTreeMap;

use nakama_schema::{AttentionRequest, AttentionRequested, QuestionOrigin};
use serde::{Deserialize, Serialize};

use super::Marks;
use crate::reducer::is_end_of_turn;
use crate::reducer::order::OrderKey;

/// How many requests are kept, newest first. Requests are dropped once a turn start or the
/// sub-agent stopping settled them, so this only bounds a session that never sends either.
pub(super) const MAX_ASKED: usize = 32;

/// How many sub-agents' marks are kept, by their newest event, besides those with a kept request,
/// which are never dropped. Generous: until `SubagentStop` is installed, sub-agents never settle,
/// and dropping one whose events still arrive would make the state depend on arrival order.
pub(super) const MAX_AGENTS: usize = 256;

/// How many sub-agent tool calls are kept, by their newest event. A sub-agent's calls outlive
/// the main agent's turns, so they are dropped only when it stops or this many newer ones came.
pub(super) const MAX_AGENT_CALLS: usize = 256;

/// How many main-agent turn starts and ends are kept, newest first: to tell whether a
/// sub-agent's wait was asked inside a turn. Each kept sub-agent request records its own nearest
/// ones as they arrive ([`Asked::turn_before`]), so trimming never changes it. A request that
/// arrives after this many newer turn starts and ends may miss the trimmed ones, so it is never
/// judged interrupted ([`Asked::blind`]).
pub(super) const MAX_TURNS: usize = 32;

/// How many settled MCP dialogs are kept, newest first.
pub(super) const MAX_DIALOGS: usize = 16;

/// How long after a request that cannot name its call that call's `tool.started` may be stamped,
/// and still be tied to it. `PreToolUse` runs async, so its helper can be stamped after the
/// `PermissionRequest` it came before, by milliseconds and, under load, up to about a second.
/// A later call with the same input is another call: the request's own `PreToolUse` was lost.
pub(super) const LOOK_AHEAD_MICROS: u64 = 5_000_000;

/// The tool name Claude Code's question tool reports, whose requests are questions.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// One `attention.requested`, kept until a turn start or its sub-agent stopping settles it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Asked {
    pub(super) key: OrderKey,
    pub(super) body: AttentionRequested,
    /// For a sub-agent's request: the nearest main-agent turn start or end before it,
    /// and after it, of every one seen while it was kept. Recorded here, not looked up in
    /// [`Marks`]'s turns, which keep only the newest few: a request can stay kept for many turns,
    /// and its turns must not change once trimmed there ([`Marks::interrupted_in_turn`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turn_before: Option<(OrderKey, TurnEdge)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turn_after: Option<(OrderKey, TurnEdge)>,
    /// The request arrived after the turns around it were trimmed ([`MAX_TURNS`]): what it
    /// recorded may miss them, so it is never judged interrupted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) blind: bool,
}

/// Whether `value` is `false`, so a flag that is off is left out of the stored state.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

impl Asked {
    /// Records a main-agent turn start or end, if it is nearer to this request than the ones
    /// recorded.
    fn see_turn(&mut self, edge: (OrderKey, TurnEdge)) {
        if edge.0 < self.key && self.turn_before.is_none_or(|before| edge > before) {
            self.turn_before = Some(edge);
        }
        if edge.0 > self.key && self.turn_after.is_none_or(|after| edge < after) {
            self.turn_after = Some(edge);
        }
    }
}

/// What ties a tool call to a request that cannot name it: the values the `tool.started` (or an
/// `attention.requested` that names the call) carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Signature {
    pub(super) prompt_id: Option<String>,
    pub(super) tool_name: String,
    pub(super) digest: String,
    /// The oldest event that carried it.
    pub(super) at: OrderKey,
}

/// The newest events of one sub-agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AgentMarks {
    /// Its newest `session.updated` saying it stopped.
    pub(super) stopped: Option<OrderKey>,
    /// Its newest `tool.*`.
    pub(super) tool: Option<OrderKey>,
    /// It runs in the background (Q48): the call that started it said so, or a turn end listed
    /// it. Its waits outlive the main agent's turns, and a prompt typed while the main turn runs
    /// never closes them. Like the rest of these marks, it is lost if the agent is dropped past
    /// [`MAX_AGENTS`] without a kept request, which can depend on arrival order (a known limit).
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) background: bool,
}

impl AgentMarks {
    fn newest(&self) -> Option<OrderKey> {
        self.stopped.max(self.tool)
    }
}

/// A main-agent turn starting or ending, as [`Marks`] keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TurnEdge {
    /// `turn.finished` or `turn.failed`.
    End,
    /// A `turn.started` from the user.
    Prompt,
    /// A `turn.started` Claude Code starts itself to report finished background work.
    TaskNotification,
}

impl TurnEdge {
    const fn starts(self) -> bool {
        matches!(self, Self::Prompt | Self::TaskNotification)
    }
}

/// An MCP dialog's newest `attention.resolved`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Dialog {
    pub(super) prompt_id: Option<String>,
    pub(super) server: String,
    pub(super) resolved: OrderKey,
}

/// Why a session needs the user, and since when (FR-13): one wait, from its requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attention {
    /// The permission (tool and summary) or question (with options) the session waits on, as its
    /// first request described it.
    pub request: AttentionRequest,
    /// The tool call the wait belongs to, when known: named by a request, or found from a
    /// request's prompt, agent, tool and input digest.
    pub tool_use_id: Option<String>,
    /// The sub-agent that waits; `None` for the main agent.
    pub agent_id: Option<String>,
    /// The MCP server whose dialog waits.
    pub mcp_server: Option<String>,
    key: OrderKey,
}

impl Attention {
    /// When the session started waiting: its first request.
    #[must_use]
    pub const fn since(&self) -> nakama_schema::Timestamp {
        self.key.timestamp()
    }

    /// Whether this is a question that ended the turn (PRD 04 FR-8).
    #[must_use]
    pub fn is_end_of_turn(&self) -> bool {
        is_end_of_turn(&self.request)
    }
}

/// Which wait a request belongs to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Wait<'a> {
    Call(&'a str),
    Dialog(Option<&'a str>, &'a str),
    Own {
        prompt_id: Option<&'a str>,
        tool_name: Option<&'a str>,
        digest: Option<&'a str>,
    },
    Reminder(Option<&'a str>),
    /// Peer messages held for approval in the session (Q86), by prompt.
    Held(Option<&'a str>),
}

impl Wait<'_> {
    /// Whether newer waits of the agent close this one, and whether a reminder can join it: a
    /// held message is not the agent asking for something.
    const fn asks(&self) -> bool {
        !matches!(self, Self::Held(_))
    }
}

/// A wait, from the requests that belong to it.
#[derive(Debug)]
struct Group<'a> {
    agent: Option<&'a str>,
    wait: Wait<'a>,
    first: &'a Asked,
    newest: OrderKey,
    members: Vec<&'a Asked>,
    /// A reminder joined it: the prompt was still open when the reminder fired.
    reminded: bool,
}

/// An open permission wait that no reminder joined, tied to its call ([`Marks::unreminded_permissions`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnremindedPermission {
    /// The call the permission is for.
    pub tool_use_id: String,
    /// The sub-agent that asked; `None` for the main agent.
    pub agent_id: Option<String>,
    /// When the newest request of the wait was asked: its reminder would have come about 6 s
    /// later.
    pub asked: nakama_schema::Timestamp,
}

/// Where a request sorts among the kept ones: by key, then by the fields that tell two requests
/// of the same microsecond apart.
#[expect(clippy::type_complexity, reason = "a sort key")]
fn order(
    asked: &Asked,
) -> (
    OrderKey,
    bool,
    Option<&str>,
    Option<&str>,
    Option<&str>,
    Option<&str>,
    Option<&str>,
) {
    let body = &asked.body;
    (
        asked.key,
        body.reminder,
        body.tool_use_id.as_deref(),
        body.agent_id.as_deref(),
        body.prompt_id.as_deref(),
        body.input_digest.as_deref(),
        body.mcp_server.as_deref(),
    )
}

/// Adds `asked` to the group of `agent` and `wait`, or starts one.
fn join<'a>(groups: &mut Vec<Group<'a>>, agent: Option<&'a str>, wait: Wait<'a>, asked: &'a Asked) {
    match groups
        .iter_mut()
        .find(|group| group.agent == agent && group.wait == wait)
    {
        Some(group) => {
            group.newest = group.newest.max(asked.key);
            group.members.push(asked);
        }
        None => groups.push(Group {
            agent,
            wait,
            first: asked,
            newest: asked.key,
            members: vec![asked],
            reminded: false,
        }),
    }
}

/// The tool a request is about, for matching it to its call.
pub(super) fn tool_name(request: &AttentionRequest) -> Option<&str> {
    match request {
        AttentionRequest::Permission { tool_name, .. } => tool_name.as_deref(),
        AttentionRequest::Question {
            origin: QuestionOrigin::AskUserQuestion,
            ..
        } => Some(ASK_USER_QUESTION),
        AttentionRequest::Question { .. } | AttentionRequest::HeldMessage { .. } => None,
    }
}

impl Marks {
    /// The waits nothing has settled, oldest first.
    pub(super) fn open_attentions(&self) -> Vec<Attention> {
        let groups = self.groups();
        groups
            .iter()
            .filter(|group| !self.closed(group, &groups) && !self.pending(group))
            .map(|group| Attention {
                request: group.first.body.request.clone(),
                tool_use_id: match group.wait {
                    Wait::Call(id) => Some(id.to_owned()),
                    _ => None,
                },
                agent_id: group.agent.map(str::to_owned),
                mcp_server: group.first.body.mcp_server.clone(),
                key: group.first.key,
            })
            .collect()
    }

    /// The open permission waits from `PermissionRequest`, tied to their call, that no reminder
    /// joined: a permission request that cannot name its call is Claude Code's
    /// `PermissionRequest`. Questions, MCP forms and end-of-turn questions are never among them.
    pub(super) fn unreminded_permissions(&self) -> Vec<UnremindedPermission> {
        let groups = self.groups();
        groups
            .iter()
            .filter(|group| !group.reminded && !self.closed(group, &groups) && !self.pending(group))
            .filter_map(|group| {
                let Wait::Call(id) = group.wait else {
                    return None;
                };
                let from_permission_request = group.members.iter().any(|member| {
                    member.body.tool_use_id.is_none()
                        && matches!(
                            member.body.request,
                            AttentionRequest::Permission {
                                tool_name: Some(_),
                                ..
                            }
                        )
                });
                from_permission_request.then(|| UnremindedPermission {
                    tool_use_id: id.to_owned(),
                    agent_id: group.agent.map(str::to_owned),
                    asked: group.newest.timestamp(),
                })
            })
            .collect()
    }

    /// The kept requests, grouped by wait, oldest wait first.
    fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group<'_>> = Vec::new();
        // `asked` is ordered by key, so each group's first request is its oldest.
        for asked in self.asked.iter().filter(|asked| !asked.body.reminder) {
            let wait = self.wait_of(asked);
            join(&mut groups, asked.body.agent_id.as_deref(), wait, asked);
        }
        // A reminder belongs to the wait of the newest earlier request of its prompt, unless that
        // wait had already closed before it: then it is a wait of its own.
        let requests = groups.len();
        for asked in self.asked.iter().filter(|asked| asked.body.reminder) {
            let prompt_id = asked.body.prompt_id.as_deref();
            let earlier = |group: &Group<'_>| {
                group
                    .members
                    .iter()
                    .filter(|member| {
                        member.key < asked.key && member.body.prompt_id.as_deref() == prompt_id
                    })
                    .map(|member| member.key)
                    .max()
            };
            let reminded = groups[..requests]
                .iter()
                .enumerate()
                .filter(|(_, group)| group.wait.asks() && earlier(group).is_some())
                .max_by_key(|(_, group)| earlier(group))
                .map(|(index, _)| index);
            if let Some(index) = reminded
                && !self.closed_before(&groups[index], &groups[..requests], asked.key)
            {
                groups[index].reminded = true;
                continue;
            }
            join(&mut groups, None, Wait::Reminder(prompt_id), asked);
        }
        groups.sort_by_key(|group| group.first.key);
        groups
    }

    /// Whether `group` closed before `at`: its call finished or was resolved, or a newer wait of
    /// the same agent was asked, between its newest request and `at`. A reminder only fires while
    /// its wait is open.
    fn closed_before(&self, group: &Group<'_>, groups: &[Group<'_>], at: OrderKey) -> bool {
        let between =
            |mark: Option<OrderKey>| mark.is_some_and(|mark| mark > group.newest && mark < at);
        let call_done = match group.wait {
            Wait::Call(id) => self
                .calls
                .get(id)
                .is_some_and(|call| between(call.finished) || between(call.resolved)),
            _ => false,
        };
        call_done
            || groups.iter().any(|other| {
                other.agent == group.agent
                    && other.wait.asks()
                    && !std::ptr::eq(other, group)
                    && between(Some(other.first.key))
            })
    }

    /// The wait a request (not a reminder) belongs to.
    fn wait_of<'a>(&'a self, asked: &'a Asked) -> Wait<'a> {
        let body = &asked.body;
        let prompt_id = body.prompt_id.as_deref();
        if matches!(body.request, AttentionRequest::HeldMessage { .. }) {
            return Wait::Held(prompt_id);
        }
        if let Some(id) = body.tool_use_id.as_deref() {
            return Wait::Call(id);
        }
        if let Some(server) = body.mcp_server.as_deref() {
            return Wait::Dialog(prompt_id, server);
        }
        let tool_name = tool_name(&body.request);
        let digest = body.input_digest.as_deref();
        if let (Some(tool_name), Some(digest)) = (tool_name, digest)
            && let Some(id) = self.matching_call(asked, tool_name, digest)
        {
            return Wait::Call(id);
        }
        Wait::Own {
            prompt_id,
            tool_name,
            digest,
        }
    }

    /// The call of `asked`: of those with its prompt, agent, tool and digest, the newest that
    /// started before it and had not finished by then, else the first that started after it,
    /// within [`LOOK_AHEAD_MICROS`].
    ///
    /// Each hook is stamped when its helper starts, but `PreToolUse` runs async and
    /// `PermissionRequest` is waited for, so a request can be stamped before its own call.
    fn matching_call<'a>(
        &'a self,
        asked: &Asked,
        tool_name: &str,
        digest: &str,
    ) -> Option<&'a str> {
        let body = &asked.body;
        let candidates = self.calls.iter().filter_map(|(id, call)| {
            let signature = call.signature.as_ref()?;
            (call.agent == body.agent_id
                && signature.prompt_id == body.prompt_id
                && signature.tool_name == tool_name
                && signature.digest == digest)
                .then_some((signature.at, id.as_str(), call))
        });
        let before = candidates
            .clone()
            .filter(|(at, _, call)| {
                *at < asked.key && call.finished.is_none_or(|finished| finished > asked.key)
            })
            .max_by_key(|(at, id, _)| (*at, *id));
        let latest = asked
            .key
            .timestamp()
            .as_micros()
            .saturating_add(LOOK_AHEAD_MICROS);
        let after = || {
            candidates
                .clone()
                .filter(|(at, _, _)| *at > asked.key && at.timestamp().as_micros() <= latest)
                .min_by_key(|(at, id, _)| (*at, *id))
        };
        before.or_else(after).map(|(_, id, _)| id)
    }

    /// Whether an event newer than `group`'s newest request settled it (module docs).
    fn closed(&self, group: &Group<'_>, groups: &[Group<'_>]) -> bool {
        let newer = |mark: Option<OrderKey>| mark > Some(group.newest);
        if newer(self.session_started) || newer(self.session_ended) {
            return true;
        }
        let call = match group.wait {
            Wait::Call(id) => self.calls.get(id),
            _ => None,
        };
        let resolved = match group.wait {
            // Nakama's own resolution of a permission with no reminder (HKH-9) counts only while
            // no reminder joined the wait, whenever that reminder arrives.
            Wait::Call(_) => {
                newer(call.and_then(|call| call.resolved))
                    || (!group.reminded && newer(call.and_then(|call| call.answered)))
            }
            Wait::Dialog(prompt_id, server) => self.dialogs.iter().any(|dialog| {
                dialog.prompt_id.as_deref() == prompt_id
                    && dialog.server == server
                    && newer(Some(dialog.resolved))
            }),
            Wait::Own { .. } | Wait::Reminder(_) | Wait::Held(_) => false,
        };
        let superseded = groups.iter().any(|other| {
            other.agent == group.agent
                && other.wait.asks()
                && !std::ptr::eq(other, group)
                && newer(Some(other.first.key))
        });
        if resolved || superseded {
            return true;
        }
        // A call's own `tool.started` never closes its wait: the request can be stamped first.
        let call_done = call.is_some_and(|call| newer(call.finished));
        match group.agent {
            None => {
                if is_end_of_turn(&group.first.body.request) {
                    // Answered by the user's next prompt, not by Claude Code's own report of
                    // finished background work (Q48); or the agent went on: a new main-agent
                    // call other than the question's own, outside such a report's turn.
                    let own = match group.wait {
                        Wait::Call(id) => Some(id),
                        _ => None,
                    };
                    // A call that started when its turns may have been trimmed is not known to be
                    // outside a `<task-notification>` turn, so it never counts.
                    let went_on = |started: Option<OrderKey>,
                                   turn: Option<(OrderKey, TurnEdge)>,
                                   blind: bool| {
                        newer(started)
                            && !blind
                            && turn.is_none_or(|(_, edge)| edge != TurnEdge::TaskNotification)
                    };
                    return newer(self.user_turn_start())
                        || newer(self.resolved_unknown)
                        || went_on(
                            self.main_tool_started_unknown,
                            self.main_tool_started_unknown_turn,
                            self.main_tool_started_unknown_blind,
                        )
                        || self.calls.iter().any(|(id, call)| {
                            call.agent.is_none()
                                && Some(id.as_str()) != own
                                && went_on(call.started, call.turn_before, call.blind)
                        });
                }
                if newer(self.turn_start()) || newer(self.resolved_unknown) {
                    return true;
                }
                newer(self.turn_finished)
                    || match group.wait {
                        Wait::Call(_) => newer(self.main_tool_unknown) || call_done,
                        _ => newer(self.main_tool),
                    }
            }
            Some(agent) => {
                let marks = self.agents.get(agent);
                let background = marks.is_some_and(|marks| marks.background);
                newer(marks.and_then(|marks| marks.stopped))
                    || (!background
                        && group
                            .members
                            .iter()
                            .max_by_key(|member| member.key)
                            .is_some_and(|newest| Self::interrupted_in_turn(newest)))
                    || match group.wait {
                        // A sub-agent asks one call at a time: another of its calls starting
                        // means this one was answered.
                        Wait::Call(own) => {
                            call_done
                                || self.calls.iter().any(|(id, call)| {
                                    id != own
                                        && call.agent.as_deref() == Some(agent)
                                        && newer(call.started)
                                })
                        }
                        _ => newer(marks.and_then(|marks| marks.tool)),
                    }
            }
        }
    }

    /// Whether a sub-agent's request was asked inside a main-agent turn that the next
    /// prompt interrupted, with no turn end between: a foreground sub-agent blocks its turn, so
    /// Esc at its prompt ends it with no hook. A wait asked after the turn ended (a background
    /// sub-agent, Q48), or followed by a turn end, stays open.
    fn interrupted_in_turn(asked: &Asked) -> bool {
        !asked.blind
            && asked.turn_before.is_some_and(|(_, edge)| edge.starts())
            && asked.turn_after.is_some_and(|(_, edge)| edge.starts())
    }

    /// Records a main-agent turn start or end, keeping the newest [`MAX_TURNS`].
    pub(super) fn turn_edge(&mut self, edge: TurnEdge, at: OrderKey) {
        let edge = (at, edge);
        // Seeing a nearer edge is never wrong for a request already kept, even one trimmed here.
        for asked in &mut self.asked {
            if asked.body.agent_id.is_some() && !asked.body.reminder {
                asked.see_turn(edge);
            }
        }
        for call in self.calls.values_mut() {
            call.turn_before = super::nearest_before(call.turn_before, edge, call.started);
        }
        self.main_tool_started_unknown_turn = super::nearest_before(
            self.main_tool_started_unknown_turn,
            edge,
            self.main_tool_started_unknown,
        );
        // An edge older than every kept one, with the list full, is trimmed at once: a request
        // that arrives later is judged without it ([`Asked::blind`]).
        if self.turns_trimmed_before(at) {
            return;
        }
        if let Err(index) = self.turns.binary_search(&edge) {
            self.turns.insert(index, edge);
        }
        let excess = self.turns.len().saturating_sub(MAX_TURNS);
        self.turns.drain(..excess);
    }

    /// Whether the kept turns are full and all newer than `at`: turns before `at` may have been
    /// trimmed.
    pub(super) fn turns_trimmed_before(&self, at: OrderKey) -> bool {
        self.turns.len() >= MAX_TURNS && self.turns.first().is_some_and(|(oldest, _)| at < *oldest)
    }

    /// Whether `group` is an end-of-turn question whose turn has not ended yet: it waits on the
    /// user only once the turn's `turn.finished` is in (PRD 04 FR-8). A turn stopped without one
    /// (Claude Desktop's Stop button) leaves it pending until the next prompt closes it.
    fn pending(&self, group: &Group<'_>) -> bool {
        group.agent.is_none()
            && is_end_of_turn(&group.first.body.request)
            && self.turn_finished <= Some(group.newest)
    }

    /// Where `agent`'s state settles: a session start or end, or the sub-agent stopping.
    pub(super) fn agent_boundary(&self, agent: &str) -> Option<OrderKey> {
        self.session_started
            .max(self.session_ended)
            .max(self.agents.get(agent).and_then(|marks| marks.stopped))
    }

    /// Records a request, unless the same one is already kept.
    pub(super) fn ask(&mut self, body: &AttentionRequested, at: OrderKey) {
        let mut asked = Asked {
            key: at,
            body: body.clone(),
            turn_before: None,
            turn_after: None,
            blind: false,
        };
        if body.agent_id.is_some() && !body.reminder {
            asked.blind = self.turns_trimmed_before(at);
            for edge in &self.turns {
                asked.see_turn(*edge);
            }
        }
        // Ordered by key, then by what tells two requests in the same microsecond apart, so the
        // order does not depend on the order they arrived in.
        if let Err(index) = self
            .asked
            .binary_search_by(|other| order(other).cmp(&order(&asked)))
        {
            self.asked.insert(index, asked);
        }
    }

    /// Records an MCP dialog's `attention.resolved`.
    pub(super) fn resolve_dialog(
        &mut self,
        prompt_id: Option<&String>,
        server: &str,
        at: OrderKey,
    ) {
        match self.dialogs.binary_search_by(|dialog| {
            (dialog.prompt_id.as_ref(), dialog.server.as_str()).cmp(&(prompt_id, server))
        }) {
            Ok(index) => {
                let dialog = &mut self.dialogs[index];
                dialog.resolved = dialog.resolved.max(at);
            }
            Err(index) => self.dialogs.insert(
                index,
                Dialog {
                    prompt_id: prompt_id.cloned(),
                    server: server.to_owned(),
                    resolved: at,
                },
            ),
        }
    }

    /// The marks of `agent`, created if needed.
    pub(super) fn agent_mut(&mut self, agent: &str) -> &mut AgentMarks {
        self.agents.entry(agent.to_owned()).or_default()
    }

    /// Drops what is settled for good, and keeps every list within its cap.
    pub(super) fn forget_settled(&mut self) {
        // A `<task-notification>` turn does not settle a question that ended the turn before, so
        // the main agent's state is kept until the user's next turn.
        let main = self.user_turn_start();
        let session = self.session_started.max(self.session_ended);
        let boundaries: BTreeMap<String, Option<OrderKey>> = self
            .agents
            .keys()
            .map(|agent| (agent.clone(), self.agent_boundary(agent)))
            .collect();
        let boundary = |agent: Option<&String>| match agent {
            None => main,
            Some(agent) => boundaries.get(agent).copied().unwrap_or(session),
        };

        self.asked.retain(|asked| {
            let agent = if asked.body.reminder {
                None
            } else {
                asked.body.agent_id.as_ref()
            };
            boundary(agent).is_none_or(|boundary| asked.key >= boundary)
        });
        let excess = self.asked.len().saturating_sub(MAX_ASKED);
        self.asked.drain(..excess);

        self.calls
            .retain(|_, call| !call.forget_before(boundary(call.agent.as_ref())));
        let mut agent_calls: Vec<(Option<OrderKey>, String)> = self
            .calls
            .iter()
            .filter(|(_, call)| call.agent.is_some())
            .map(|(id, call)| (call.newest(), id.clone()))
            .collect();
        if agent_calls.len() > MAX_AGENT_CALLS {
            agent_calls.sort();
            for (_, id) in &agent_calls[..agent_calls.len() - MAX_AGENT_CALLS] {
                self.calls.remove(id);
            }
        }

        if self.agents.len() > MAX_AGENTS {
            // An agent with a kept request is never dropped: its stop or tool events close it.
            let asking: std::collections::BTreeSet<&String> = self
                .asked
                .iter()
                .filter_map(|asked| asked.body.agent_id.as_ref())
                .collect();
            let mut idle: Vec<(Option<OrderKey>, String)> = self
                .agents
                .iter()
                .filter(|(agent, _)| !asking.contains(agent))
                .map(|(agent, marks)| (marks.newest(), agent.clone()))
                .collect();
            idle.sort();
            let excess = (self.agents.len() - MAX_AGENTS).min(idle.len());
            for (_, agent) in &idle[..excess] {
                self.agents.remove(agent);
            }
        }

        self.dialogs
            .retain(|dialog| session.is_none_or(|session| dialog.resolved >= session));
        while self.dialogs.len() > MAX_DIALOGS {
            if let Some(oldest) = self
                .dialogs
                .iter()
                .enumerate()
                .min_by_key(|(_, dialog)| (dialog.resolved, &dialog.prompt_id, &dialog.server))
                .map(|(index, _)| index)
            {
                self.dialogs.remove(oldest);
            }
        }
    }
}
