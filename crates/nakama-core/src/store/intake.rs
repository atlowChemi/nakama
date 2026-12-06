//! What the store asks beyond the event itself (ING-7): the launching app of a session's process,
//! and whether the session is ignored.

use std::collections::HashMap;

use nakama_schema::{EventBody, SessionEvent, SessionKey, Timestamp};
use rusqlite::Connection;

use super::StoreError;
use crate::launcher::Launcher;
use crate::reducer::{Launch, SessionState, Status, reduce};

/// What the store asks about each incoming event, beyond the event itself. Every method has a
/// default that asks nothing, which [`NoIntake`] keeps.
pub trait Intake: std::fmt::Debug {
    /// Whether [`Intake::launcher`] resolves launching apps at all. When it does not, the store
    /// leaves each session's launch as it is.
    fn resolves_launchers(&self) -> bool {
        false
    }

    /// The launching app of process `pid`, which an event seen at `seen_at` reported
    /// ([`crate::launcher::of_process`]). Asked once per process.
    fn launcher(&mut self, pid: u32, seen_at: Timestamp) -> Option<Launcher> {
        let _ = (pid, seen_at);
        None
    }

    /// Whether a session in one of these project folders is ignored: its event is then dropped,
    /// before its launcher is looked up.
    fn ignores_folders(&self, folders: &[&str]) -> bool {
        let _ = folders;
        false
    }

    /// When process `pid`, which an event seen at `seen_at` reported, started: recorded with the
    /// session's launch so liveness can tell later whether the PID still belongs to the same
    /// process ([`crate::liveness`]). `None` when unknown, or when the process now holding the PID
    /// started after `seen_at` (it is another process). Asked with [`Intake::launcher`].
    fn process_started(&mut self, pid: u32, seen_at: Timestamp) -> Option<Timestamp> {
        let _ = (pid, seen_at);
        None
    }

    /// Whether a session launched by `launcher` is ignored: its event is then dropped.
    fn ignores_launcher(&self, launcher: &Launcher) -> bool {
        let _ = launcher;
        false
    }
}

/// An intake that asks nothing: no launching apps, nothing ignored.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoIntake;

impl Intake for NoIntake {}

/// The session's launch once `event` is applied: kept while its process is the same, resolved
/// through `intake` for a process seen for the first time, and again when another process resumes
/// the session: its `session.started`, or any event of it that revives the Ended session (a resume
/// whose `session.started` never arrived), also one on the dead process's PID that another process
/// now holds. A later event of an older process never changes it.
pub(super) fn launch(
    before: Option<&SessionState>,
    event: &SessionEvent,
    intake: &mut dyn Intake,
) -> Option<Launch> {
    let known = before.and_then(SessionState::launch);
    let (Some(pid), true) = (event.pid, intake.resolves_launchers()) else {
        return known.cloned();
    };
    let restarts = || matches!(event.body, EventBody::SessionStarted(_)) || revives(before, event);
    match known {
        Some(launch) if launch.pid == pid => match taken_over(before, launch, event, intake) {
            Some(started) => Some(Launch {
                pid,
                launcher: intake.launcher(pid, event.timestamp),
                started: Some(started),
            }),
            None => Some(launch.clone()),
        },
        Some(launch) if !restarts() => Some(launch.clone()),
        _ => Some(Launch {
            pid,
            launcher: intake.launcher(pid, event.timestamp),
            started: intake.process_started(pid, event.timestamp),
        }),
    }
}

/// When the process that sent `event` started, if it is another process than `launch`'s on the
/// same PID and the session `before` is Ended: a resume that got the dead process's PID back. The
/// session's state then revives once it has the new launch ([`SessionState::set_launch`]).
fn taken_over(
    before: Option<&SessionState>,
    launch: &Launch,
    event: &SessionEvent,
    intake: &mut dyn Intake,
) -> Option<Timestamp> {
    let ended = before.is_some_and(|state| state.status() == Status::Ended);
    if !ended || matches!(event.body, EventBody::SessionEnded(_)) {
        return None;
    }
    intake
        .process_started(launch.pid, event.timestamp)
        .filter(|&started| Some(started) != launch.started)
}

/// Whether `event` takes the Ended session `before` out of Ended.
fn revives(before: Option<&SessionState>, event: &SessionEvent) -> bool {
    before.is_some_and(|state| {
        state.status() == Status::Ended
            && reduce(Some(state.clone()), event).status() != Status::Ended
    })
}

/// The project folders an event's session is matched by: the one the event or the stored session
/// reports (`project_dir`, else where it started). The event's working directory stands in only
/// when neither has one, since it follows `cd`.
pub(super) fn folders<'a>(
    before: Option<&'a SessionState>,
    event: &'a SessionEvent,
) -> Vec<&'a str> {
    let facts = before.map(SessionState::facts);
    let mut folders: Vec<&str> = [
        event.project_dir.as_ref(),
        facts.and_then(|facts| facts.project_dir.get()),
        facts.and_then(|facts| facts.start_cwd.get()),
    ]
    .into_iter()
    .flatten()
    .map(String::as_str)
    .collect();
    if folders.is_empty()
        && let Some(cwd) = &event.cwd
    {
        folders.push(cwd);
    }
    folders
}

impl super::Store {
    /// Every session not Ended, as stored, such as those the ignore list came to hide
    /// ([`crate::retention::end_ignored`]).
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored state cannot be read.
    pub fn open_sessions(&self) -> Result<Vec<SessionState>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT state FROM sessions WHERE status != 'ended'")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|state| Ok(serde_json::from_str(&state?)?))
            .collect()
    }

    /// The keys of every session not Ended that has a PID, for liveness to check at startup
    /// ([`crate::liveness`]).
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn open_with_pid(&self) -> Result<Vec<SessionKey>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT source, session_id FROM sessions WHERE status != 'ended' AND pid IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut keys = Vec::new();
        for row in rows {
            let (source, id) = row?;
            if let Some(source) = super::source_from_name(&source) {
                keys.push(SessionKey { source, id });
            }
        }
        Ok(keys)
    }
}

/// The launch each stored session has, by source name and session id, so a replay keeps it.
pub(super) fn stored_launches(
    conn: &Connection,
) -> Result<HashMap<(&'static str, String), Launch>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT source, session_id, json_extract(state, '$.launch') FROM sessions
         WHERE json_extract(state, '$.launch') IS NOT NULL",
    )?;
    let mut rows = statement.query([])?;
    let mut launches = HashMap::new();
    while let Some(row) = rows.next()? {
        let source: String = row.get(0)?;
        let Some(source) = super::source_from_name(&source) else {
            continue;
        };
        let launch: Launch = serde_json::from_str(&row.get::<_, String>(2)?)?;
        launches.insert((super::source_name(source), row.get(1)?), launch);
    }
    Ok(launches)
}

#[cfg(test)]
mod tests;
