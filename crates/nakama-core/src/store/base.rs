//! A session's stored facts (spec question Q32): the plain columns of its `sessions` row that
//! keep what [`SessionBase`] holds, so a session outlives the events that set its facts.

use nakama_schema::{EventKind, SessionKey, Timestamp};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use super::{StoreError, micros, source_from_name, source_name, status_name};
use crate::reducer::{BaseChild, SessionBase, SessionState};

/// One started host session in the `child_sessions` column.
#[derive(Serialize, Deserialize)]
struct ChildColumn {
    host_session_id: String,
    title: Option<String>,
    at_us: u64,
}

/// Saves `state`: its reducer state and its facts, keeping whether its events were trimmed.
pub(super) fn save_session(conn: &Connection, state: &SessionState) -> Result<(), StoreError> {
    let base = state.base();
    let children: Vec<ChildColumn> = base
        .child_sessions
        .iter()
        .map(|child| ChildColumn {
            host_session_id: child.host_session_id.clone(),
            title: child.title.clone(),
            at_us: child.at.as_micros(),
        })
        .collect();
    conn.execute(
        "INSERT INTO sessions
             (source, session_id, status, status_since_us, first_event_at_us, last_event_at_us,
              state, last_event_kind, ended_at_us, end_reason, tool, pid, title, host_title, cwd,
              project_dir, start_cwd, host_session_id, start_source, parent_session,
              transcript_path, child_sessions)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22)
         ON CONFLICT (source, session_id) DO UPDATE SET
             status = excluded.status,
             status_since_us = excluded.status_since_us,
             first_event_at_us = excluded.first_event_at_us,
             last_event_at_us = excluded.last_event_at_us,
             state = excluded.state,
             last_event_kind = excluded.last_event_kind,
             ended_at_us = excluded.ended_at_us,
             end_reason = excluded.end_reason,
             tool = excluded.tool,
             pid = excluded.pid,
             title = excluded.title,
             host_title = excluded.host_title,
             cwd = excluded.cwd,
             project_dir = excluded.project_dir,
             start_cwd = excluded.start_cwd,
             host_session_id = excluded.host_session_id,
             start_source = excluded.start_source,
             parent_session = excluded.parent_session,
             transcript_path = excluded.transcript_path,
             child_sessions = excluded.child_sessions",
        params![
            source_name(state.key().source),
            state.key().id,
            status_name(state.status()),
            micros(state.status_since()),
            micros(state.first_event_at()),
            micros(state.last_event_at()),
            serde_json::to_string(state)?,
            base.last_event_kind.as_str(),
            base.ended_at.map(micros),
            base.end_reason,
            base.tool.as_ref().map(serde_json::to_string).transpose()?,
            base.pid,
            base.title,
            base.host_title,
            base.cwd,
            base.project_dir,
            base.start_cwd,
            base.host_session_id,
            base.start_source,
            base.parent_session
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
            base.transcript_path,
            (!children.is_empty())
                .then(|| serde_json::to_string(&children))
                .transpose()?,
        ],
    )?;
    Ok(())
}

/// The bases of every session whose events retention trimmed, in key order.
pub(super) fn trimmed_bases(conn: &Connection) -> Result<Vec<SessionBase>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT source, session_id, first_event_at_us, last_event_at_us, last_event_kind,
                ended_at_us, end_reason, tool, pid, title, host_title, cwd, project_dir,
                start_cwd, host_session_id, start_source, parent_session, transcript_path,
                child_sessions
         FROM sessions WHERE events_trimmed = 1 ORDER BY source, session_id",
    )?;
    let mut rows = statement.query([])?;
    let mut bases = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(base) = read_base(row)? {
            bases.push(base);
        }
    }
    Ok(bases)
}

/// The base in `row`; `None` for a source this build does not know.
fn read_base(row: &Row<'_>) -> Result<Option<SessionBase>, StoreError> {
    let Some(source) = source_from_name(&row.get::<_, String>(0)?) else {
        return Ok(None);
    };
    let timestamp = |index: usize| -> Result<Option<Timestamp>, StoreError> {
        Ok(row
            .get::<_, Option<i64>>(index)?
            .map(|us| Timestamp::from_micros(u64::try_from(us).unwrap_or(0))))
    };
    let json = |index: usize| row.get::<_, Option<String>>(index);
    let last_event_kind = json(4)?
        .and_then(|kind| serde_json::from_value::<EventKind>(serde_json::Value::String(kind)).ok())
        .unwrap_or(EventKind::SessionUpdated);
    let children: Vec<ChildColumn> = json(18)?
        .map(|text| serde_json::from_str(&text))
        .transpose()?
        .unwrap_or_default();
    Ok(Some(SessionBase {
        key: SessionKey {
            source,
            id: row.get(1)?,
        },
        first_event_at: timestamp(2)?.unwrap_or(Timestamp::from_micros(0)),
        last_event_at: timestamp(3)?.unwrap_or(Timestamp::from_micros(0)),
        last_event_kind,
        ended_at: timestamp(5)?,
        end_reason: row.get(6)?,
        tool: json(7)?
            .map(|tool| serde_json::from_str(&tool))
            .transpose()?,
        pid: row.get(8)?,
        title: row.get(9)?,
        host_title: row.get(10)?,
        cwd: row.get(11)?,
        project_dir: row.get(12)?,
        start_cwd: row.get(13)?,
        host_session_id: row.get(14)?,
        start_source: row.get(15)?,
        parent_session: json(16)?
            .map(|key| serde_json::from_str(&key))
            .transpose()?,
        transcript_path: row.get(17)?,
        child_sessions: children
            .into_iter()
            .map(|child| BaseChild {
                host_session_id: child.host_session_id,
                title: child.title,
                at: Timestamp::from_micros(child.at_us),
            })
            .collect(),
    }))
}

/// Marks `key`'s events as trimmed: a rebuild starts it from its base.
pub(super) fn mark_trimmed(conn: &Connection, key: &SessionKey) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE sessions SET events_trimmed = 1
         WHERE source = ?1 AND session_id = ?2 AND events_trimmed = 0",
        params![source_name(key.source), key.id],
    )?;
    Ok(())
}
