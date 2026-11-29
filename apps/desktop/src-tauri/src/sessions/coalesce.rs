//! Coalescing of session changes into [`SessionsChanged`] events (PRD 03 FR-19).
//!
//! A burst of tool events changes the same few sessions many times a second. [`run`] sends the
//! first change after a quiet spell at once, so a status change shows without delay, then at most
//! one event per interval. Changes that arrive in between are merged, keeping the newest summary
//! of each session, and go out together when the interval ends: the last change always arrives.
//!
//! Time comes from [`tokio::time`], so tests run it in virtual time with a paused clock.

use std::collections::HashMap;
use std::time::Duration;

use nakama_core::reducer::SessionState;
use nakama_schema::SessionKey;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::{SessionSummary, SessionsChanged};

/// The shortest time between two events: at most five per second.
pub const INTERVAL: Duration = Duration::from_millis(200);

/// Emits the changes from `changes` through `emit`, at most one event per `interval`, until the
/// sending side is dropped and everything it sent has been emitted.
/// Each changed state becomes a summary through `summarize`.
pub async fn run(
    mut changes: UnboundedReceiver<Vec<SessionState>>,
    interval: Duration,
    summarize: impl Fn(&SessionState) -> SessionSummary,
    mut emit: impl FnMut(SessionsChanged),
) {
    let mut pending = Pending::default();
    // The earliest the next event may go out; `None` until the first one has.
    let mut next_emit: Option<Instant> = None;
    while let Some(changed) = changes.recv().await {
        pending.extend(&changed, &summarize);
        if let Some(at) = next_emit {
            // Returns at once when the interval has already passed.
            tokio::time::sleep_until(at).await;
        }
        // Take everything that arrived meanwhile, so the event carries the newest state.
        while let Ok(changed) = changes.try_recv() {
            pending.extend(&changed, &summarize);
        }
        if pending.is_empty() {
            continue;
        }
        emit(pending.take());
        next_emit = Some(Instant::now() + interval);
    }
}

/// The sessions changed since the last event: the newest summary of each, in the order the
/// sessions first changed.
#[derive(Debug, Default)]
struct Pending {
    sessions: Vec<SessionSummary>,
    index: HashMap<SessionKey, usize>,
}

impl Pending {
    fn extend(
        &mut self,
        changed: &[SessionState],
        summarize: impl Fn(&SessionState) -> SessionSummary,
    ) {
        for state in changed {
            let summary = summarize(state);
            if let Some(&at) = self.index.get(&summary.key) {
                self.sessions[at] = summary;
            } else {
                self.index.insert(summary.key.clone(), self.sessions.len());
                self.sessions.push(summary);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    fn take(&mut self) -> SessionsChanged {
        self.index.clear();
        SessionsChanged {
            sessions: std::mem::take(&mut self.sessions),
        }
    }
}
