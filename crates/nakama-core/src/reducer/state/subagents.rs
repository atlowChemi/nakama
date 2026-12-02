//! A session's running sub-agents (HKH-6, spec question Q48), from `SubagentStart` and
//! `SubagentStop` (`session.updated`) and from the background sub-agents a `turn.finished` lists.
//!
//! What is kept is a few keys per sub-agent and the newest list, so the running set is worked out
//! at read time and is the same in any arrival order:
//!
//! - A sub-agent runs from its start until its stop. Ids are never reused, so a stop ends it
//!   whatever order the two arrive in.
//! - A turn's end lists the sub-agents still running in the background. One that started before
//!   the newest such list and is not on it has stopped, even if its `SubagentStop` never came.
//!   One on that list runs even without a start (an install without `SubagentStart`).
//! - A session start or end (a new process, or none) ends every sub-agent before it.

use std::collections::BTreeMap;

use nakama_schema::{BackgroundSubagent, EventBody, SessionEvent, SubagentState};
use serde::{Deserialize, Serialize};

use super::bump;
use crate::reducer::order::{Fact, OrderKey};

/// How many sub-agents are kept per run of a session. Past this, those that stopped longest
/// ago are dropped first, then those that started longest ago.
///
/// **Known limit:** past the bound, the result can depend on arrival order. Which sub-agent is
/// dropped depends on what has arrived so far, and an event of a dropped one that arrives later
/// starts it again (a late start without its stop reads as running until the next turn end that
/// lists background sub-agents, or the next session start or end). It takes more than 256
/// sub-agents in one run and such a delivery order. A floor that drops late events at or below
/// the evicted keys would also drop late events of sub-agents still kept, so it is not used.
pub(crate) const MAX_SUBAGENTS: usize = 256;

/// How many sub-agents of one background list are kept, in the order listed.
pub(crate) const MAX_BACKGROUND: usize = 64;

/// A sub-agent that is running, as the session shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningSubagent {
    /// The sub-agent's id.
    pub agent_id: String,
    /// The sub-agent's type, as the agent names it.
    pub agent_type: Option<String>,
}

/// One sub-agent's newest start and stop, and its type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SubagentMarks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    started: Option<OrderKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<OrderKey>,
    /// From the newest start or stop that named one.
    #[serde(default)]
    agent_type: Fact<String>,
}

impl SubagentMarks {
    fn newest(&self) -> Option<OrderKey> {
        self.started.max(self.stopped)
    }

    /// Forgets keys older than `boundary`; whether nothing is left.
    fn forget_before(&mut self, boundary: OrderKey) -> bool {
        self.started.take_if(|key| *key < boundary);
        self.stopped.take_if(|key| *key < boundary);
        if self.agent_type.key().is_some_and(|key| key < boundary) {
            self.agent_type = Fact::default();
        }
        self.newest().is_none()
    }
}

/// The newest turn end that listed the sub-agents running in the background.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Background {
    at: OrderKey,
    /// Their ids, each with its type.
    running: BTreeMap<String, Option<String>>,
}

/// A session's sub-agents (module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subagents {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    agents: BTreeMap<String, SubagentMarks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<Background>,
}

impl Subagents {
    /// Records what `event` says about sub-agents.
    pub(super) fn apply(&mut self, event: &SessionEvent, at: OrderKey) {
        match &event.body {
            EventBody::SessionUpdated(body) => {
                let Some(activity) = &body.subagent else {
                    return;
                };
                let marks = self.agents.entry(activity.agent_id.clone()).or_default();
                match activity.state {
                    SubagentState::Started => bump(&mut marks.started, at),
                    SubagentState::Stopped => bump(&mut marks.stopped, at),
                }
                if let Some(agent_type) = &activity.agent_type {
                    marks.agent_type.set(agent_type.clone(), at);
                }
            }
            EventBody::TurnFinished(body) => {
                if let Some(listed) = &body.background_subagents {
                    self.list(listed, at);
                }
            }
            _ => {}
        }
    }

    /// Records a turn end's background list, unless a newer one is in. Two lists at the same key
    /// are merged, so the result does not depend on which came first.
    fn list(&mut self, listed: &[BackgroundSubagent], at: OrderKey) {
        let running = listed
            .iter()
            .take(MAX_BACKGROUND)
            .map(|agent| (agent.agent_id.clone(), agent.agent_type.clone()));
        match &mut self.background {
            Some(background) if background.at > at => {}
            Some(background) if background.at == at => {
                for (id, agent_type) in running {
                    let kept = background.running.entry(id).or_default();
                    *kept = (*kept).clone().max(agent_type);
                }
            }
            _ => {
                self.background = Some(Background {
                    at,
                    running: running.collect(),
                });
            }
        }
    }

    /// Forgets what is older than `boundary` (the newest session start or end): each sub-agent's
    /// older keys, so a late event of an earlier run is forgotten whenever it arrives, and an
    /// older list. Then the oldest sub-agents past [`MAX_SUBAGENTS`].
    pub(super) fn forget_before(&mut self, boundary: Option<OrderKey>) {
        if let Some(boundary) = boundary {
            self.agents
                .retain(|_, marks| !marks.forget_before(boundary));
            self.background
                .take_if(|background| background.at < boundary);
        }
        let excess = self.agents.len().saturating_sub(MAX_SUBAGENTS);
        if excess > 0 {
            let mut oldest: Vec<(bool, Option<OrderKey>, String)> = self
                .agents
                .iter()
                .map(|(id, marks)| (marks.stopped.is_none(), marks.newest(), id.clone()))
                .collect();
            oldest.sort();
            for (_, _, id) in &oldest[..excess] {
                self.agents.remove(id);
            }
        }
    }

    /// The sub-agents running, by id. Everything before the newest session start or end is
    /// already forgotten ([`Self::forget_before`]).
    pub(super) fn running(&self) -> Vec<RunningSubagent> {
        let background = self.background.as_ref();
        let listed = |id: &str| background.is_some_and(|b| b.running.contains_key(id));
        let mut running: BTreeMap<&str, Option<&String>> = BTreeMap::new();
        for (id, marks) in &self.agents {
            let Some(started) = marks.started else {
                continue;
            };
            let unlisted = background.is_some_and(|b| started < b.at) && !listed(id);
            if marks.stopped.is_none() && !unlisted {
                running.insert(id, marks.agent_type.get());
            }
        }
        for (id, agent_type) in background.iter().flat_map(|b| &b.running) {
            let stopped = self
                .agents
                .get(id)
                .is_some_and(|marks| marks.stopped.is_some());
            if !stopped {
                let known = self.agents.get(id).and_then(|marks| marks.agent_type.get());
                running
                    .entry(id)
                    .or_insert_with(|| known.or(agent_type.as_ref()));
            }
        }
        running
            .into_iter()
            .map(|(id, agent_type)| RunningSubagent {
                agent_id: id.to_owned(),
                agent_type: agent_type.cloned(),
            })
            .collect()
    }
}
