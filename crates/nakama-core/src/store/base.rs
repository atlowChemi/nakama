//! A session's stored facts (spec question Q32): the plain columns of its `sessions` row that
//! keep what [`SessionBase`] holds, so a session outlives the events that set its facts.

use nakama_schema::{EventKind, SessionKey, Timestamp};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use super::{StoreError, micros, source_from_name, source_name, status_name};
use crate::reducer::{BaseChild, BaseFolder, OrderKey, SessionBase, SessionState, Status};

/// One started host session in the `child_sessions` column.
#[derive(Serialize, Deserialize)]
struct ChildColumn {
    host_session_id: String,
    title: Option<String>,
    at_us: u64,
}

/// One reported host session in the `host_reports` column.
#[derive(Serialize, Deserialize)]
struct ReportColumn {
    host_session_id: String,
    at_us: u64,
    precedence: u8,
}

/// One folder in the `cwds` column.
#[derive(Serialize, Deserialize)]
struct FolderColumn {
    folder: String,
    last_us: u64,
    last_precedence: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run_precedence: Option<u8>,
}

fn key_of(us: u64, precedence: u8) -> OrderKey {
    OrderKey::from_parts(Timestamp::from_micros(us), precedence)
}

/// `items` as a JSON array, or NULL when there are none.
fn json_array<T: Serialize>(items: &[T]) -> Result<Option<String>, StoreError> {
    Ok((!items.is_empty())
        .then(|| serde_json::to_string(items))
        .transpose()?)
}

/// Inserts or updates a session row: its reducer state and its facts.
const SAVE: &str = "INSERT INTO sessions
             (source, session_id, status, status_since_us, first_event_at_us, last_event_at_us,
              state, last_event_kind, ended_at_us, end_reason, tool, pid, title, host_title, cwd,
              project_dir, start_cwd, host_session_id, start_source, parent_session,
              transcript_path, child_sessions, inbox_socket, permission_mode, effort,
              last_prompt_preview, last_message_preview, host_reports, cwds, ended_seen_us)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)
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
             child_sessions = excluded.child_sessions,
             inbox_socket = excluded.inbox_socket,
             permission_mode = excluded.permission_mode,
             effort = excluded.effort,
             last_prompt_preview = excluded.last_prompt_preview,
             last_message_preview = excluded.last_message_preview,
             host_reports = excluded.host_reports,
             cwds = excluded.cwds,
             -- Kept while the session stays Ended; set when it becomes Ended.
             ended_seen_us = CASE
                 WHEN excluded.ended_seen_us IS NULL THEN NULL
                 ELSE COALESCE(sessions.ended_seen_us, excluded.ended_seen_us)
             END";

/// The base's lists, as their JSON columns: started host sessions, host session reports and
/// folders worked in.
fn lists(base: &SessionBase) -> Result<[Option<String>; 3], StoreError> {
    let children: Vec<ChildColumn> = base
        .child_sessions
        .iter()
        .map(|child| ChildColumn {
            host_session_id: child.host_session_id.clone(),
            title: child.title.clone(),
            at_us: child.at.as_micros(),
        })
        .collect();
    let reports: Vec<ReportColumn> = base
        .host_reports
        .iter()
        .map(|(host, at)| ReportColumn {
            host_session_id: host.clone(),
            at_us: at.timestamp().as_micros(),
            precedence: at.precedence(),
        })
        .collect();
    let folders: Vec<FolderColumn> = base
        .cwds
        .iter()
        .map(|folder| FolderColumn {
            folder: folder.folder.clone(),
            last_us: folder.last.timestamp().as_micros(),
            last_precedence: folder.last.precedence(),
            run_us: folder.in_run.map(|at| at.timestamp().as_micros()),
            run_precedence: folder.in_run.map(OrderKey::precedence),
        })
        .collect();
    Ok([
        json_array(&children)?,
        json_array(&reports)?,
        json_array(&folders)?,
    ])
}

/// Saves `state`: its reducer state and its facts, keeping whether its events were trimmed.
/// `now` is when it is stored: an end stored now starts its retention now (`ended_seen_us`).
pub(super) fn save_session(
    conn: &Connection,
    state: &SessionState,
    now: Timestamp,
) -> Result<(), StoreError> {
    let base = state.base();
    let [children, reports, folders] = lists(&base)?;
    let ended = state.status() == Status::Ended;
    conn.execute(
        SAVE,
        params![
            source_name(state.key().source),
            state.key().id,
            status_name(state.status()),
            micros(state.status_since()),
            micros(state.first_event_at()),
            // Never later than now: a session a producer dated in the future still goes stale.
            micros(state.last_event_at().min(now)),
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
            children,
            base.inbox_socket,
            base.permission_mode,
            base.effort,
            base.last_prompt_preview,
            base.last_message_preview,
            reports,
            folders,
            ended.then(|| micros(now)),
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
                child_sessions, inbox_socket, permission_mode, effort, last_prompt_preview,
                last_message_preview, host_reports, cwds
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

/// The JSON array in column `index`; empty when it is NULL.
fn array<T: for<'de> Deserialize<'de>>(row: &Row<'_>, index: usize) -> Result<Vec<T>, StoreError> {
    Ok(row
        .get::<_, Option<String>>(index)?
        .map(|text| serde_json::from_str(&text))
        .transpose()?
        .unwrap_or_default())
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
    let children: Vec<ChildColumn> = array(row, 18)?;
    let reports: Vec<ReportColumn> = array(row, 24)?;
    let folders: Vec<FolderColumn> = array(row, 25)?;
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
        inbox_socket: row.get(19)?,
        permission_mode: row.get(20)?,
        effort: row.get(21)?,
        last_prompt_preview: row.get(22)?,
        last_message_preview: row.get(23)?,
        child_sessions: children
            .into_iter()
            .map(|child| BaseChild {
                host_session_id: child.host_session_id,
                title: child.title,
                at: Timestamp::from_micros(child.at_us),
            })
            .collect(),
        host_reports: reports
            .into_iter()
            .map(|report| {
                (
                    report.host_session_id,
                    key_of(report.at_us, report.precedence),
                )
            })
            .collect(),
        cwds: folders
            .into_iter()
            .map(|folder| BaseFolder {
                folder: folder.folder,
                last: key_of(folder.last_us, folder.last_precedence),
                in_run: folder
                    .run_us
                    .zip(folder.run_precedence)
                    .map(|(us, precedence)| key_of(us, precedence)),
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
