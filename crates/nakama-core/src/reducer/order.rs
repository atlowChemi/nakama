//! Ordering keys and last-writer-wins facts (spec question Q3).

use nakama_schema::{EventBody, EventKind, SessionEvent, Timestamp};
use serde::{Deserialize, Serialize};

/// Where an event sits in its session's history: the producer's microsecond timestamp, then the
/// hook precedence of its kind ([`precedence`]) to break ties.
///
/// Keys compare by timestamp first and precedence second. An event is *older* than another when
/// its key is strictly smaller; two events with equal keys are not older than each other, so the
/// one applied last wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OrderKey {
    timestamp: Timestamp,
    precedence: u8,
}

impl OrderKey {
    /// The key of an event.
    #[must_use]
    pub const fn of(event: &SessionEvent) -> Self {
        Self {
            timestamp: event.timestamp,
            precedence: precedence(&event.body),
        }
    }

    /// The key of an event of `kind` at `timestamp`, for state that outlived its events (a
    /// session's stored facts, spec question Q32).
    #[must_use]
    pub(crate) const fn new(timestamp: Timestamp, kind: EventKind) -> Self {
        Self {
            timestamp,
            precedence: kind_precedence(kind),
        }
    }

    /// A key from its parts, as [`OrderKey::timestamp`] and [`OrderKey::precedence`] give them,
    /// for one the store kept.
    #[must_use]
    pub(crate) const fn from_parts(timestamp: Timestamp, precedence: u8) -> Self {
        Self {
            timestamp,
            precedence,
        }
    }

    /// The tie-break rank of the event's kind ([`precedence`]).
    #[must_use]
    pub const fn precedence(self) -> u8 {
        self.precedence
    }

    /// The event's timestamp.
    #[must_use]
    pub const fn timestamp(self) -> Timestamp {
        self.timestamp
    }
}

/// Tie-break rank for events with the same timestamp: the order in which Claude Code fires the
/// hooks behind them within a session.
///
/// | Rank | Kind                  | Hook                                   |
/// | ---- | --------------------- | -------------------------------------- |
/// | 0    | `session.started`     | `SessionStart`                         |
/// | 1    | `turn.started`        | `UserPromptSubmit`                     |
/// | 2    | `session.updated`     | facts only (plan, sub-agents, mode)    |
/// | 3    | `tool.started`        | `PreToolUse`                           |
/// | 4    | `attention.requested` | `PermissionRequest`, `AskUserQuestion` |
/// | 5    | `attention.resolved`  | the answer                             |
/// | 6    | `tool.finished`       | `PostToolUse`, `PostToolUseFailure`    |
/// | 7    | `turn.failed`         | `StopFailure`                          |
/// | 8    | `turn.finished`       | `Stop`                                 |
/// | 9    | `session.ended`       | `SessionEnd`                           |
///
/// So `tool.started` sorts before the `attention.requested` it raises, and `tool.finished` before
/// the `turn.finished` that follows it.
#[must_use]
pub const fn precedence(body: &EventBody) -> u8 {
    kind_precedence(body.event_kind())
}

/// [`precedence`] by the event's kind alone.
const fn kind_precedence(kind: EventKind) -> u8 {
    match kind {
        EventKind::SessionStarted => 0,
        EventKind::TurnStarted => 1,
        EventKind::SessionUpdated => 2,
        EventKind::ToolStarted => 3,
        EventKind::AttentionRequested => 4,
        EventKind::AttentionResolved => 5,
        EventKind::ToolFinished => 6,
        EventKind::TurnFailed => 7,
        EventKind::TurnFinished => 8,
        EventKind::SessionEnded => 9,
    }
}

/// A session fact that events carry, such as its title or working directory.
///
/// Each fact is its own kind of state: it keeps the value from the newest event that carried it,
/// whatever other events arrived since. A late event can still fill in a fact no newer event has
/// set, but never overwrites a newer value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact<T> {
    slot: Option<(T, OrderKey)>,
}

impl<T> Default for Fact<T> {
    fn default() -> Self {
        Self { slot: None }
    }
}

impl<T> Fact<T> {
    /// The current value, if any event has carried one.
    #[must_use]
    pub fn get(&self) -> Option<&T> {
        self.slot.as_ref().map(|(value, _)| value)
    }

    /// When the event that set the current value happened.
    #[must_use]
    pub fn updated_at(&self) -> Option<Timestamp> {
        self.slot.as_ref().map(|(_, key)| key.timestamp())
    }

    /// The key of the event that set the current value.
    #[must_use]
    pub(crate) fn key(&self) -> Option<OrderKey> {
        self.slot.as_ref().map(|(_, key)| *key)
    }

    /// Sets the value unless a newer event already set one.
    pub(crate) fn set(&mut self, value: T, at: OrderKey) {
        if self.slot.as_ref().is_none_or(|(_, key)| at >= *key) {
            self.slot = Some((value, at));
        }
    }

    /// Sets the value unless an older event, or one at the same key, already set one: the oldest
    /// value wins whatever order the events arrive in, except between two events with the same
    /// key (timestamp and precedence), where the first applied wins.
    pub(crate) fn set_first(&mut self, value: T, at: OrderKey) {
        if self.slot.as_ref().is_none_or(|(_, key)| at < *key) {
            self.slot = Some((value, at));
        }
    }

    /// Sets the value if the event carried one.
    pub(crate) fn set_some(&mut self, value: Option<&T>, at: OrderKey)
    where
        T: Clone,
    {
        if let Some(value) = value {
            self.set(value.clone(), at);
        }
    }
}

/// A session fact that stays where the session started, such as its project folder.
///
/// It keeps the value from the newest `session.started` that carried one, so a session resumed
/// elsewhere (`claude --resume <id>` from another folder) moves with its new process. Until a
/// `session.started` carries one, the oldest value any event carried stands. Later events of the
/// same process never move it, however late they arrive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartFact<T> {
    at_start: Fact<T>,
    first: Fact<T>,
}

impl<T> Default for StartFact<T> {
    fn default() -> Self {
        Self {
            at_start: Fact::default(),
            first: Fact::default(),
        }
    }
}

impl<T: Clone> StartFact<T> {
    /// The value from the newest `session.started` that carried one, else the oldest seen.
    #[must_use]
    pub fn get(&self) -> Option<&T> {
        self.at_start.get().or_else(|| self.first.get())
    }

    /// Records the value an event carried, if any.
    pub(crate) fn set_some(&mut self, value: Option<&T>, at: OrderKey, starts_session: bool) {
        let Some(value) = value else {
            return;
        };
        if starts_session {
            self.at_start.set(value.clone(), at);
        }
        self.first.set_first(value.clone(), at);
    }
}

/// The distinct values a session's events carried, such as the folders it worked in, and which
/// of them the current run carried (from the newest `session.started` on), in the order it first
/// carried them.
///
/// The [`Seen::CAP`] values seen most recently are kept. Which ones those are, and whether each
/// was seen in the current run, is the same whatever order the events arrive in. So is the order
/// of the current run's values, except when a `session.started` arrives after events of its own
/// run: a value those events carried that was seen before that start too is then ordered by its
/// newest event (the run's first sighting of it is not kept).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen<T> {
    /// Ordered by value.
    values: Vec<Sighting<T>>,
    /// The newest `session.started` seen: where the current run begins.
    run: Option<OrderKey>,
}

/// One value [`Seen`] keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sighting<T> {
    value: T,
    /// The newest event that carried it.
    last: OrderKey,
    /// The oldest event of the current run that carried it; `None` when the run has not.
    in_run: Option<OrderKey>,
}

impl<T> Default for Seen<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            run: None,
        }
    }
}

impl<T: Clone + Ord> Seen<T> {
    /// How many values are kept.
    pub const CAP: usize = 16;

    /// Every value kept, with its newest event and, when the current run carried it, the run's
    /// first event that did: what a session's stored facts keep of it (spec question Q32).
    pub(crate) fn sightings(&self) -> impl Iterator<Item = (&T, OrderKey, Option<OrderKey>)> {
        self.values
            .iter()
            .map(|seen| (&seen.value, seen.last, seen.in_run))
    }

    /// Puts back a value as [`Seen::sightings`] gave it, into a `Seen` with no run yet.
    pub(crate) fn seed(&mut self, value: T, last: OrderKey, in_run: Option<OrderKey>) {
        if let Err(index) = self.values.binary_search_by(|seen| seen.value.cmp(&value)) {
            self.values.insert(
                index,
                Sighting {
                    value,
                    last,
                    in_run,
                },
            );
        }
    }

    /// Every value kept, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.values.iter().map(|seen| &seen.value)
    }

    /// The values the current run carried, by its first event that carried each, oldest first
    /// (then by value).
    pub fn in_run(&self) -> impl Iterator<Item = &T> {
        let mut values: Vec<_> = self
            .values
            .iter()
            .filter_map(|seen| seen.in_run.map(|at| (at, &seen.value)))
            .collect();
        values.sort();
        values.into_iter().map(|(_, value)| value)
    }

    /// Records the value an event carried, if any; `starts_run` when the event is a
    /// `session.started`.
    pub(crate) fn add(&mut self, value: Option<&T>, at: OrderKey, starts_run: bool) {
        if starts_run && self.run.is_none_or(|run| at > run) {
            self.run = Some(at);
            for seen in &mut self.values {
                if seen.in_run.is_none_or(|first| first < at) {
                    // Events of the new run that arrived before its start: the newest one stands
                    // in for the first.
                    seen.in_run = (seen.last >= at).then_some(seen.last);
                }
            }
        }
        let Some(value) = value else {
            return;
        };
        let in_run = self.run.is_none_or(|run| at >= run).then_some(at);
        match self.values.binary_search_by(|seen| seen.value.cmp(value)) {
            Ok(index) => {
                let seen = &mut self.values[index];
                seen.last = seen.last.max(at);
                seen.in_run = match (seen.in_run, in_run) {
                    (Some(first), Some(at)) => Some(first.min(at)),
                    (first, at) => first.or(at),
                };
            }
            Err(index) => self.values.insert(
                index,
                Sighting {
                    value: value.clone(),
                    last: at,
                    in_run,
                },
            ),
        }
        if self.values.len() > Self::CAP
            && let Some(stalest) = self
                .values
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (a.last, &a.value).cmp(&(b.last, &b.value)))
                .map(|(index, _)| index)
        {
            self.values.remove(stalest);
        }
    }
}
