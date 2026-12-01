//! Coalescing of session changes into [`SessionsChanged`] events (PRD 03 FR-19).
//!
//! A burst of tool events changes the same few sessions many times a second. [`run`] sends the
//! first change after a quiet spell at once, so a status change shows without delay, then at most
//! one event per interval. Changes that arrive in between are merged and go out together when the
//! interval ends: the last change always arrives.
//!
//! The task keeps the newest state of every session it has seen, and builds summaries only when
//! an event goes out, so an event always carries each session's newest state and the newest
//! answer about its project folder. A session is sent again when its folder's answer arrives
//! ([`Change::Resolved`]), from that kept state, without reading the store; a folder → sessions
//! index finds them. A session is indexed under every folder its place depends on: its project
//! folder, and the folders it worked in, one of which takes the project folder's place when that
//! is in no repository.
//!
//! Sessions retention deleted ([`Change::Removed`]) are forgotten, index and all, and sent to the
//! UI at once as [`SessionsRemoved`]. Their keys are kept, so a state a command read before the
//! delete ([`Change::Seen`], which may arrive after it) cannot bring one back, and a later
//! [`Change::Resolved`] never sends it again. Only a new committed state does: an event that
//! arrived after the delete starts the session anew.
//!
//! A session the ignore list hides is sent by key only, under [`SessionsChanged::hidden`]. When the
//! list changes ([`Change::Refilter`]), every session kept is sent again;
//! deleted ones are forgotten already, so they never come back that way.
//!
//! Time comes from [`tokio::time`], so tests run it in virtual time with a paused clock.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use nakama_core::reducer::SessionState;
use nakama_schema::SessionKey;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::{DeletedKeys, SessionSummary, SessionsChanged, SessionsRemoved};

/// The shortest time between two events: at most five per second.
pub const INTERVAL: Duration = Duration::from_millis(200);

/// What the task is told.
#[derive(Debug)]
pub enum Change {
    /// States the ingest server committed, in commit order. Sent to the UI.
    Committed(Vec<SessionState>),
    /// States read from the store for a command, which the UI already has. Kept only for sessions
    /// the task has not seen yet (a committed state is never older than a read one it replaces),
    /// so their sessions can be sent again when their folder resolves. Not sent.
    Seen(Vec<SessionState>),
    /// A project folder's answer arrived or changed: its sessions are sent again.
    Resolved(PathBuf),
    /// Retention deleted these sessions from the store: forgotten, and sent to the UI at once.
    Removed(Vec<SessionKey>),
    /// The ignore list changed: every session is sent again, visible or hidden.
    Refilter,
}

/// Emits the changes from `changes` through `emit`, at most one event per `interval`, until the
/// sending side is dropped and everything it sent has been emitted. Each session's summary is
/// built through `summarize` when its event goes out, or listed as hidden when `summarize` gives
/// none (the ignore list hides it); `folder` names the folders a state's session is indexed under.
/// Deleted sessions go out through `emit_removed` as soon as they arrive, before any later change.
pub async fn run(
    mut changes: UnboundedReceiver<Change>,
    interval: Duration,
    summarize: impl Fn(&SessionState) -> Option<SessionSummary>,
    folder: impl Fn(&SessionState) -> Vec<PathBuf>,
    mut emit: impl FnMut(SessionsChanged),
    mut emit_removed: impl FnMut(SessionsRemoved),
) {
    let mut sessions = Sessions::default();
    // The earliest the next event may go out; `None` until the first one has.
    let mut next_emit: Option<Instant> = None;
    while let Some(change) = changes.recv().await {
        sessions.apply(change, &folder);
        sessions.flush_removed(&mut emit_removed);
        if sessions.pending.is_empty() {
            continue;
        }
        if let Some(at) = next_emit {
            // Returns at once when the interval has already passed.
            tokio::time::sleep_until(at).await;
        }
        // Take everything that arrived meanwhile, so the event carries the newest state.
        while let Ok(change) = changes.try_recv() {
            sessions.apply(change, &folder);
            sessions.flush_removed(&mut emit_removed);
        }
        if sessions.pending.is_empty() {
            continue;
        }
        emit(sessions.take(&summarize));
        next_emit = Some(Instant::now() + interval);
    }
}

/// The newest state of every session seen, which sessions changed since the last event, and which
/// sessions are in each project folder. A session retention deleted is forgotten, and its key kept
/// in `deleted` until a new committed state starts it anew (module docs).
#[derive(Debug, Default)]
struct Sessions {
    states: HashMap<SessionKey, SessionState>,
    by_folder: HashMap<PathBuf, HashSet<SessionKey>>,
    folder_of: HashMap<SessionKey, Vec<PathBuf>>,
    /// Sessions to send, in the order they first changed since the last event.
    pending: Vec<SessionKey>,
    queued: HashSet<SessionKey>,
    /// Sessions retention deleted, so a state read before the delete cannot bring one back.
    deleted: DeletedKeys,
    /// Deleted sessions not sent to the UI yet.
    removed: Vec<SessionKey>,
}

impl Sessions {
    fn apply(&mut self, change: Change, folder: impl Fn(&SessionState) -> Vec<PathBuf>) {
        match change {
            Change::Committed(states) => {
                for state in states {
                    let key = state.key().clone();
                    // A session deleted before this commit: the event started it anew.
                    if self.deleted.remove(&key) {
                        self.states.remove(&key);
                    }
                    if self.keep(state, &folder, false) {
                        self.mark(key);
                    }
                }
            }
            Change::Seen(states) => {
                for state in states {
                    if !self.deleted.contains(state.key()) {
                        self.keep(state, &folder, true);
                    }
                }
            }
            Change::Removed(keys) => {
                for key in keys {
                    self.forget(&key);
                    self.deleted.insert(key.clone());
                    if !self.removed.contains(&key) {
                        self.removed.push(key);
                    }
                }
            }
            Change::Resolved(resolved) => {
                let keys: Vec<_> = self
                    .by_folder
                    .get(&resolved)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect();
                for key in keys {
                    self.mark(key);
                }
            }
            Change::Refilter => {
                let keys: Vec<_> = self.states.keys().cloned().collect();
                for key in keys {
                    self.mark(key);
                }
            }
        }
    }

    /// Keeps `state` unless the kept one is newer: by the reducer's order of its newest event,
    /// and, for a state read for a command, unless one is kept at all. Whether it was kept.
    fn keep(
        &mut self,
        state: SessionState,
        folder: impl Fn(&SessionState) -> Vec<PathBuf>,
        only_if_new: bool,
    ) -> bool {
        let key = state.key().clone();
        if let Some(kept) = self.states.get(&key)
            && (only_if_new || kept.last_event_key() > state.last_event_key())
        {
            return false;
        }
        self.unindex(&key);
        let paths = folder(&state);
        for path in &paths {
            self.by_folder
                .entry(path.clone())
                .or_default()
                .insert(key.clone());
        }
        if !paths.is_empty() {
            self.folder_of.insert(key.clone(), paths);
        }
        self.states.insert(key, state);
        true
    }

    /// Drops `key` from the folder index.
    fn unindex(&mut self, key: &SessionKey) {
        for old in self.folder_of.remove(key).into_iter().flatten() {
            if let Some(keys) = self.by_folder.get_mut(&old) {
                keys.remove(key);
                if keys.is_empty() {
                    self.by_folder.remove(&old);
                }
            }
        }
    }

    /// Forgets a deleted session: its state, its folders and any change not sent yet.
    fn forget(&mut self, key: &SessionKey) {
        self.unindex(key);
        self.states.remove(key);
        if self.queued.remove(key) {
            self.pending.retain(|pending| pending != key);
        }
    }

    /// Sends the deleted sessions not sent yet.
    fn flush_removed(&mut self, emit_removed: &mut impl FnMut(SessionsRemoved)) {
        if !self.removed.is_empty() {
            emit_removed(SessionsRemoved {
                sessions: std::mem::take(&mut self.removed),
            });
        }
    }

    fn mark(&mut self, key: SessionKey) {
        if self.queued.insert(key.clone()) {
            self.pending.push(key);
        }
    }

    fn take(
        &mut self,
        summarize: impl Fn(&SessionState) -> Option<SessionSummary>,
    ) -> SessionsChanged {
        self.queued.clear();
        let mut changed = SessionsChanged {
            sessions: Vec::new(),
            hidden: Vec::new(),
        };
        for key in std::mem::take(&mut self.pending) {
            let Some(state) = self.states.get(&key) else {
                continue;
            };
            match summarize(state) {
                Some(summary) => changed.sessions.push(summary),
                None => changed.hidden.push(key),
            }
        }
        changed
    }
}
