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
//!   prompt, agent, tool and input digest that started before it and had not finished by then;
//! - an MCP dialog belongs to its prompt and server;
//! - a reminder (`Notification` `permission_prompt`) belongs to the newest other request of its
//!   prompt that came before it, and adds nothing to it. With none, it is a wait of its own;
//! - anything else is a wait of its own prompt, agent, tool and digest.
//!
//! A wait is asked by its oldest request, and waits since then.
//!
//! # Closing (Q7, Q48)
//!
//! A wait is closed by an event newer than its newest request:
//!
//! - a session start or end;
//! - its call's `attention.resolved`, or its dialog's;
//! - a newer wait of the same agent: an agent asks for one thing at a time (HKH-P1b);
//! - for the main agent: a new prompt, a failed turn, or an `attention.resolved` that names no
//!   call and no dialog; unless it is an end-of-turn question, a
//!   turn end, and a newer event of its call (any tool event of the main agent when it has no
//!   call); an end-of-turn question also closes when the main agent starts another call;
//! - for a sub-agent, which can still wait after the main agent's turn ended: that sub-agent
//!   stopping, and a newer event of its call (any tool event of that sub-agent when it has no
//!   call). The main agent's prompts and turn ends never close it.

use std::collections::BTreeMap;

use nakama_schema::{AttentionRequest, AttentionRequested, QuestionOrigin};
use serde::{Deserialize, Serialize};

use super::Marks;
use crate::reducer::is_end_of_turn;
use crate::reducer::order::OrderKey;

/// How many requests are kept, newest first. Requests are dropped once a turn start or the
/// sub-agent stopping settled them, so this only bounds a session that never sends either.
pub(super) const MAX_ASKED: usize = 32;

/// How many sub-agents' marks are kept, by their newest event.
pub(super) const MAX_AGENTS: usize = 16;

/// How many sub-agent tool calls are kept, by their newest event. A sub-agent's calls outlive
/// the main agent's turns, so they are dropped only when it stops or this many newer ones came.
pub(super) const MAX_AGENT_CALLS: usize = 64;

/// How many settled MCP dialogs are kept, newest first.
pub(super) const MAX_DIALOGS: usize = 16;

/// The tool name Claude Code's question tool reports, whose requests are questions.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// One `attention.requested`, kept until a turn start or its sub-agent stopping settles it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Asked {
    pub(super) key: OrderKey,
    pub(super) body: AttentionRequested,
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
}

impl AgentMarks {
    fn newest(&self) -> Option<OrderKey> {
        self.stopped.max(self.tool)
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
}

/// A wait, from the requests that belong to it.
#[derive(Debug)]
struct Group<'a> {
    agent: Option<&'a str>,
    wait: Wait<'a>,
    first: &'a Asked,
    newest: OrderKey,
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

/// The tool a request is about, for matching it to its call.
pub(super) fn tool_name(request: &AttentionRequest) -> Option<&str> {
    match request {
        AttentionRequest::Permission { tool_name, .. } => tool_name.as_deref(),
        AttentionRequest::Question {
            origin: QuestionOrigin::AskUserQuestion,
            ..
        } => Some(ASK_USER_QUESTION),
        AttentionRequest::Question { .. } => None,
    }
}

impl Marks {
    /// The waits nothing has settled, oldest first.
    pub(super) fn open_attentions(&self) -> Vec<Attention> {
        let groups = self.groups();
        groups
            .iter()
            .filter(|group| !self.closed(group, &groups))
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

    /// The kept requests, grouped by wait, oldest wait first.
    fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group<'_>> = Vec::new();
        // `asked` is ordered by key, so each group's first request is its oldest.
        for asked in &self.asked {
            let body = &asked.body;
            let Some(wait) = self.wait_of(asked) else {
                continue;
            };
            let agent = if body.reminder {
                None
            } else {
                body.agent_id.as_deref()
            };
            match groups
                .iter_mut()
                .find(|group| group.agent == agent && group.wait == wait)
            {
                Some(group) => group.newest = group.newest.max(asked.key),
                None => groups.push(Group {
                    agent,
                    wait,
                    first: asked,
                    newest: asked.key,
                }),
            }
        }
        groups
    }

    /// The wait `asked` belongs to; `None` for a reminder of an earlier request.
    fn wait_of<'a>(&'a self, asked: &'a Asked) -> Option<Wait<'a>> {
        let body = &asked.body;
        let prompt_id = body.prompt_id.as_deref();
        if body.reminder {
            let reminds = self.asked.iter().any(|other| {
                !other.body.reminder
                    && other.key < asked.key
                    && other.body.prompt_id.as_deref() == prompt_id
            });
            return (!reminds).then_some(Wait::Reminder(prompt_id));
        }
        if let Some(id) = body.tool_use_id.as_deref() {
            return Some(Wait::Call(id));
        }
        if let Some(server) = body.mcp_server.as_deref() {
            return Some(Wait::Dialog(prompt_id, server));
        }
        let tool_name = tool_name(&body.request);
        let digest = body.input_digest.as_deref();
        if let (Some(tool_name), Some(digest)) = (tool_name, digest)
            && let Some(id) = self.matching_call(asked, tool_name, digest)
        {
            return Some(Wait::Call(id));
        }
        Some(Wait::Own {
            prompt_id,
            tool_name,
            digest,
        })
    }

    /// The newest call with `asked`'s prompt, agent, tool and digest that started before it and
    /// had not finished by then.
    fn matching_call<'a>(
        &'a self,
        asked: &Asked,
        tool_name: &str,
        digest: &str,
    ) -> Option<&'a str> {
        let body = &asked.body;
        self.calls
            .iter()
            .filter(|(_, call)| {
                call.agent == body.agent_id
                    && call.finished.is_none_or(|finished| finished > asked.key)
                    && call.signature.as_ref().is_some_and(|signature| {
                        signature.at < asked.key
                            && signature.prompt_id == body.prompt_id
                            && signature.tool_name == tool_name
                            && signature.digest == digest
                    })
            })
            .max_by_key(|(id, call)| (call.signature.as_ref().map(|s| s.at), *id))
            .map(|(id, _)| id.as_str())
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
            Wait::Call(_) => newer(call.and_then(|call| call.resolved)),
            Wait::Dialog(prompt_id, server) => self.dialogs.iter().any(|dialog| {
                dialog.prompt_id.as_deref() == prompt_id
                    && dialog.server == server
                    && newer(Some(dialog.resolved))
            }),
            Wait::Own { .. } | Wait::Reminder(_) => false,
        };
        let superseded = groups.iter().any(|other| {
            other.agent == group.agent
                && !std::ptr::eq(other, group)
                && newer(Some(other.first.key))
        });
        if resolved || superseded {
            return true;
        }
        let call_moved = call.is_some_and(|call| newer(call.started) || newer(call.finished));
        match group.agent {
            None => {
                if newer(self.turn_start()) || newer(self.resolved_unknown) {
                    return true;
                }
                if is_end_of_turn(&group.first.body.request) {
                    // A new main-agent call other than the question's own: the agent went on.
                    let own = match group.wait {
                        Wait::Call(id) => Some(id),
                        _ => None,
                    };
                    return newer(self.main_tool_started_unknown)
                        || self.calls.iter().any(|(id, call)| {
                            call.agent.is_none() && Some(id.as_str()) != own && newer(call.started)
                        });
                }
                newer(self.turn_finished)
                    || match group.wait {
                        Wait::Call(_) => newer(self.main_tool_unknown) || call_moved,
                        _ => newer(self.main_tool),
                    }
            }
            Some(agent) => {
                let marks = self.agents.get(agent);
                newer(marks.and_then(|marks| marks.stopped))
                    || match group.wait {
                        Wait::Call(_) => call_moved,
                        _ => newer(marks.and_then(|marks| marks.tool)),
                    }
            }
        }
    }

    /// Where `agent`'s state settles: a session start or end, or the sub-agent stopping.
    pub(super) fn agent_boundary(&self, agent: &str) -> Option<OrderKey> {
        self.session_started
            .max(self.session_ended)
            .max(self.agents.get(agent).and_then(|marks| marks.stopped))
    }

    /// Records a request, unless the same one is already kept.
    pub(super) fn ask(&mut self, body: &AttentionRequested, at: OrderKey) {
        let asked = Asked {
            key: at,
            body: body.clone(),
        };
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
        let main = self.turn_start();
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
            let mut agents: Vec<(Option<OrderKey>, String)> = self
                .agents
                .iter()
                .map(|(agent, marks)| (marks.newest(), agent.clone()))
                .collect();
            agents.sort();
            for (_, agent) in &agents[..agents.len() - MAX_AGENTS] {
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
