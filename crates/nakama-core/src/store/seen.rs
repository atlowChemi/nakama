//! When the user last saw each session (PRD 03 FR-18b): what Unread is judged against
//! ([`SessionState::unread`]). Not an event: the store keeps it in the session's stored state, and
//! carries it over when it rebuilds sessions from their events, like the launch.

use std::collections::HashMap;

use nakama_schema::{SessionKey, Timestamp};
use rusqlite::{Connection, Transaction, params};

use super::{STATE_FORMAT, Store, StoreError, load_session, source_from_name, source_name};
use crate::reducer::{OrderKey, SessionState};

/// The first [`STATE_FORMAT`] that records when the user saw a session. A database written in an
/// older one never tracked it: its sessions count as seen when it is rebuilt, so upgrading does
/// not mark every finished session Unread at once.
pub(super) const SEEN_SINCE_FORMAT: i64 = 11;

const _: () = assert!(SEEN_SINCE_FORMAT <= STATE_FORMAT);

impl Store {
    /// Records that the user saw the session `key` at `at`: opened its conversation in Nakama or
    /// marked it read ([`SessionState::mark_seen`]). Only ever moves forward.
    ///
    /// Returns the session's new state when that changed whether it is Unread, the only part of it
    /// the user sees; `None` otherwise: no such session is stored, it was already seen at `at` or
    /// later, or only the time it was seen moved (it is saved all the same). A caller that marks a
    /// session read whenever it changes therefore never loops.
    ///
    /// # Errors
    ///
    /// On a database or serialization error. Nothing changes then.
    pub fn mark_seen(
        &mut self,
        key: &SessionKey,
        at: Timestamp,
    ) -> Result<Option<SessionState>, StoreError> {
        let tx = self.write()?;
        let changed = mark_seen_in(&tx, key, at)?;
        tx.commit()?;
        Ok(changed)
    }
}

/// [`Store::mark_seen`] in `tx`. Only the stored state changes: no plain column holds when the
/// session was seen, and none of them depends on it.
fn mark_seen_in(
    tx: &Transaction<'_>,
    key: &SessionKey,
    at: Timestamp,
) -> Result<Option<SessionState>, StoreError> {
    let Some(mut state) = load_session(tx, key)? else {
        return Ok(None);
    };
    let unread = state.unread();
    if !state.mark_seen(at) {
        return Ok(None);
    }
    tx.execute(
        "UPDATE sessions SET state = ?3 WHERE source = ?1 AND session_id = ?2",
        params![
            source_name(key.source),
            key.id,
            serde_json::to_string(&state)?
        ],
    )?;
    Ok((state.unread() != unread).then_some(state))
}

/// What Unread is judged by, for each session whose events were trimmed, by source name and
/// session id: the keys of the agent's last message and of the newest event that answered one, so
/// a replay keeps them although the events are gone ([`SessionState::restore_unread`]).
pub(super) fn stored_unread_marks(
    conn: &Connection,
) -> Result<HashMap<(&'static str, String), UnreadMarks>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT source, session_id, json_extract(state, '$.marks.message'),
                json_extract(state, '$.marks.answered')
         FROM sessions WHERE events_trimmed = 1",
    )?;
    let mut rows = statement.query([])?;
    let mut marks = HashMap::new();
    // A mark written in another format reads as none: the rebuild goes on without it.
    let key = |text: Option<String>| text.and_then(|text| serde_json::from_str(&text).ok());
    while let Some(row) = rows.next()? {
        let source: String = row.get(0)?;
        let Some(source) = source_from_name(&source) else {
            continue;
        };
        let found = UnreadMarks {
            message: key(row.get(2)?),
            answered: key(row.get(3)?),
        };
        if found.message.is_some() || found.answered.is_some() {
            marks.insert((source_name(source), row.get(1)?), found);
        }
    }
    Ok(marks)
}

/// A trimmed session's stored marks that Unread is judged by ([`stored_unread_marks`]).
pub(super) struct UnreadMarks {
    pub(super) message: Option<OrderKey>,
    pub(super) answered: Option<OrderKey>,
}

/// When the user last saw each stored session, by source name and session id, so a replay keeps
/// it.
pub(super) fn stored_seen(
    conn: &Connection,
) -> Result<HashMap<(&'static str, String), Timestamp>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT source, session_id, json_extract(state, '$.seen') FROM sessions
         WHERE json_extract(state, '$.seen') IS NOT NULL",
    )?;
    let mut rows = statement.query([])?;
    let mut seen = HashMap::new();
    while let Some(row) = rows.next()? {
        let source: String = row.get(0)?;
        let Some(source) = source_from_name(&source) else {
            continue;
        };
        let Ok(at) = u64::try_from(row.get::<_, i64>(2)?) else {
            continue;
        };
        seen.insert(
            (source_name(source), row.get(1)?),
            Timestamp::from_micros(at),
        );
    }
    Ok(seen)
}
