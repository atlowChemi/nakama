//! Permission prompts the user answered without a hook saying so (HKH-9, spec question Q54).
//!
//! Claude Code fires no hook when the user answers a permission prompt: Allow shows only as the
//! call's `PostToolUse`, once the tool finishes, so a long command would keep its session Needs
//! you for as long as it runs. But `Notification` (`permission_prompt`) fires 6.0 to 6.2 s after
//! `PermissionRequest` while the prompt is still open, and only then (HKH-P1, HKH-P1b). So a
//! permission wait with no reminder [`GRACE`] after its request has been answered.
//!
//! The reducer has no clock, so the backend closes such a wait: at the request's time plus
//! [`GRACE`], it writes a synthetic `attention.resolved` for the call, marked `no_reminder`
//! ([`answer`]). The reducer lets that close the wait only while no reminder joined it, so a
//! reminder that arrives after it still keeps the wait open, in any arrival order.
//!
//! It applies only:
//!
//! - to a permission from `PermissionRequest` that is tied to its call. `AskUserQuestion` gets
//!   reminders too, but a question can be open for minutes, and whether a question still open
//!   after 6 s always gets one was not checked; MCP forms get no reminder at all;
//! - while Nakama's `Notification` hook is installed and Claude Code runs hooks ([`Reminders`],
//!   which the app sets from the installer's health): without it, every prompt would look
//!   answered.
//!
//! The store thread asks [`due`] after each batch it commits, and for the stored sessions at
//! startup, whether or not prompts are reminded yet. The answering thread ([`spawn`]) wakes at
//! each time due and has the store thread write what is due then ([`answers`]), as Nakama's own
//! events, like retention's synthetic ends. The switch is checked only then: while it is off
//! (the app has not checked the install yet, or the hook is missing), nothing is written, and the
//! sessions still waiting are tried again every [`RETRY`], so a prompt that arrived before the
//! app's first check is answered once the switch turns on. Each synthetic event's
//! id comes from the session, the call and the request's time, so writing it twice stores it once.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use nakama_schema::{
    AttentionResolved, EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey,
    Timestamp,
};

use crate::reducer::{SessionState, UnremindedPermission};
use crate::retention::Clock;

/// How long after a permission request its reminder must have come, if the prompt was still
/// open: the reminder fires 6.0 to 6.2 s after it (HKH-P1, HKH-P1b), and its helper may start
/// late under load.
pub const GRACE: Duration = Duration::from_secs(8);

/// How soon a session whose answer was due while prompts were not known to be reminded is tried
/// again.
pub const RETRY: Duration = Duration::from_secs(2);

/// The longest the answering thread sleeps with nothing due, so a clock that jumps is noticed.
const MAX_SLEEP: Duration = Duration::from_mins(1);

/// Whether permission prompts are reminded: Nakama's `Notification` hook is installed, and Claude
/// Code runs hooks. Shared between the ingest server and the app, which sets it from the
/// installer's health. Off until set, so nothing is answered before the app knows.
#[derive(Debug, Clone, Default)]
pub struct Reminders(Arc<AtomicBool>);

impl Reminders {
    /// Records whether prompts are reminded.
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }

    /// Whether prompts are reminded.
    #[must_use]
    pub fn on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// `at` plus `span`, saturating.
fn after(at: Timestamp, span: Duration) -> Timestamp {
    let span = u64::try_from(span.as_micros()).unwrap_or(u64::MAX);
    Timestamp::from_micros(at.as_micros().saturating_add(span))
}

/// When the next synthetic answer of `state` is due: the earliest open permission wait with no
/// reminder, `grace` after its request. `None` when none is open.
#[must_use]
pub fn due(state: &SessionState, grace: Duration) -> Option<Timestamp> {
    state
        .unreminded_permissions()
        .iter()
        .map(|wait| after(wait.asked, grace))
        .min()
}

/// The synthetic answers of `state` due by `now` ([`answer`]).
#[must_use]
pub fn answers(state: &SessionState, now: Timestamp, grace: Duration) -> Vec<SessionEvent> {
    state
        .unreminded_permissions()
        .iter()
        .filter(|wait| after(wait.asked, grace) <= now)
        .map(|wait| answer(state, wait, grace))
        .collect()
}

/// The synthetic `attention.resolved` that closes `wait` of `state`, unless a reminder joins it:
/// dated `grace` after the request, with an id from the session, the call and the request's time.
#[must_use]
pub fn answer(state: &SessionState, wait: &UnremindedPermission, grace: Duration) -> SessionEvent {
    let key = state.key();
    let source = serde_json::to_value(key.source)
        .ok()
        .and_then(|source| source.as_str().map(str::to_owned))
        .unwrap_or_default();
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!(
            "nakama-answered-{source}-{}-{}-{}",
            key.id,
            wait.tool_use_id,
            wait.asked.as_micros()
        ),
        timestamp: after(wait.asked, grace),
        session: key.clone(),
        tool: state
            .facts()
            .tool
            .get()
            .cloned()
            .unwrap_or(ReportingTool::Unknown { process_name: None }),
        pid: None,
        cwd: None,
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: Some(wait.tool_use_id.clone()),
            no_reminder: true,
            ..AttentionResolved::default()
        }),
    }
}

/// What the answering thread asks of the store thread.
pub(crate) trait Jobs {
    /// Writes the synthetic answers of `keys` due by `now`, while prompts are reminded. Returns
    /// the sessions that had an answer due but were not answered because they are not: to try
    /// again later.
    ///
    /// # Errors
    ///
    /// When the store thread has stopped.
    fn answer(&mut self, keys: Vec<SessionKey>, now: Timestamp) -> Result<Vec<SessionKey>, Closed>;
}

/// The store thread has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Closed;

/// A message to the answering thread.
#[derive(Debug)]
pub(crate) enum Due {
    /// `key` has an answer due at this time.
    At(SessionKey, Timestamp),
    /// Wakes the thread, to stop.
    Wake,
}

/// Where the store thread sends what is due.
pub(crate) type Schedule = mpsc::Sender<Due>;

/// The running answering thread.
#[derive(Debug)]
pub(crate) struct AnsweringThread {
    stop: Arc<AtomicBool>,
    wake: Schedule,
    thread: Option<JoinHandle<()>>,
}

/// A schedule for the store thread, and its receiving end for [`spawn`].
pub(crate) fn schedule() -> (Schedule, mpsc::Receiver<Due>) {
    mpsc::channel()
}

/// Starts the answering thread: it wakes at each time `due` receives, and has `jobs` write what
/// is due then.
pub(crate) fn spawn(
    mut jobs: impl Jobs + Send + 'static,
    wake: Schedule,
    due: mpsc::Receiver<Due>,
    clock: Clock,
) -> std::io::Result<AnsweringThread> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("nakama-answered".to_owned())
        .spawn(move || {
            let mut pending: BTreeMap<Timestamp, Vec<SessionKey>> = BTreeMap::new();
            while !stopping.load(Ordering::Relaxed) {
                let now = clock();
                let ready: Vec<Timestamp> = pending.range(..=now).map(|(at, _)| *at).collect();
                let mut keys: Vec<SessionKey> = Vec::new();
                for key in ready.iter().filter_map(|at| pending.remove(at)).flatten() {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                if !keys.is_empty() {
                    let Ok(deferred) = jobs.answer(keys, now) else {
                        break;
                    };
                    if !deferred.is_empty() {
                        pending
                            .entry(after(now, RETRY))
                            .or_default()
                            .extend(deferred);
                    }
                }
                let sleep = pending.keys().next().map_or(MAX_SLEEP, |next| {
                    Duration::from_micros(next.as_micros().saturating_sub(now.as_micros()))
                        .min(MAX_SLEEP)
                });
                match due.recv_timeout(sleep) {
                    Ok(Due::At(key, at)) => {
                        let keys = pending.entry(at).or_default();
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                    Ok(Due::Wake) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })?;
    Ok(AnsweringThread {
        stop,
        wake,
        thread: Some(thread),
    })
}

impl AnsweringThread {
    /// Stops the thread and waits for it. Blocks.
    pub(crate) fn stop(self) {
        drop(self);
    }
}

/// Dropping the handle stops the thread too: it holds a handle to the store thread, which would
/// otherwise never finish.
impl Drop for AnsweringThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.wake.send(Due::Wake);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the answering thread panicked");
        }
    }
}

#[cfg(test)]
mod tests;
