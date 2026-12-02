//! Schema migrations, tracked in SQLite's `user_version`.
//!
//! Migration `n` (1-based) moves the database from version `n - 1` to `n`. Each one runs in its
//! own transaction together with the version bump, so a failed migration leaves the database at
//! the previous version. Migrations are only ever appended: never edit one that has shipped.
//!
//! A change to the stored session state's shape (the reducer's serde form) needs a migration too,
//! one that rebuilds `sessions` from `events` ([`super::Store::rebuild`]). Migrations are SQL only
//! today; the first such change adds a Rust step to this runner.

use rusqlite::{Connection, TransactionBehavior};

use super::StoreError;

/// Version 1: the event log, the session table and store settings.
const V1: &str = "
CREATE TABLE events (
    -- Arrival order. AUTOINCREMENT never reuses a number, even after retention deletes the
    -- newest rows, so replaying by seq always follows arrival order.
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The producer's event id (deduplication, PRD 03 FR-5).
    id           TEXT    NOT NULL UNIQUE,
    source       TEXT    NOT NULL,
    session_id   TEXT    NOT NULL,
    timestamp_us INTEGER NOT NULL,
    kind         TEXT    NOT NULL,
    -- The whole event as JSON, in the wire format (nakama_schema::SessionEvent).
    event        TEXT    NOT NULL
) STRICT;

CREATE INDEX events_by_session ON events (source, session_id, seq);
CREATE INDEX events_by_time ON events (timestamp_us);

-- Append-only: rows may be deleted by retention (PRD 03 FR-7), never changed.
CREATE TRIGGER events_are_append_only BEFORE UPDATE ON events
BEGIN
    SELECT RAISE(ABORT, 'events are append-only');
END;

CREATE TABLE sessions (
    source            TEXT    NOT NULL,
    session_id        TEXT    NOT NULL,
    status            TEXT    NOT NULL,
    status_since_us   INTEGER NOT NULL,
    first_event_at_us INTEGER NOT NULL,
    last_event_at_us  INTEGER NOT NULL,
    -- The reducer's state as JSON (nakama_core::reducer::SessionState).
    state             TEXT    NOT NULL,
    PRIMARY KEY (source, session_id)
) STRICT, WITHOUT ROWID;

-- Store settings, such as the format the session states were written in (`state_format`).
CREATE TABLE meta (
    key   TEXT    NOT NULL PRIMARY KEY,
    value INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
";

/// Version 2: the host session index (`store::links`). Both tables are derived from the events
/// and rebuilt with `sessions`; `STATE_FORMAT` 4 (and each later one) makes the first open after
/// this migration rebuild them.
const V2: &str = "
-- Host app session ids (Claude Desktop's local_<uuid>) and the sessions whose events carried
-- them. One host session can hold several sessions (`/clear` starts a new one).
CREATE TABLE session_hosts (
    host_session_id TEXT NOT NULL,
    source          TEXT NOT NULL,
    session_id      TEXT NOT NULL,
    PRIMARY KEY (host_session_id, source, session_id)
) STRICT, WITHOUT ROWID;

-- Host sessions a session started (Claude Desktop's start_session): the started host session id
-- and the starting session.
CREATE TABLE session_children (
    host_session_id TEXT NOT NULL,
    source          TEXT NOT NULL,
    session_id      TEXT NOT NULL,
    PRIMARY KEY (host_session_id, source, session_id)
) STRICT, WITHOUT ROWID;
";

/// Version 3: retention (ING-6, spec question Q32). The `sessions` row becomes the source of
/// truth and events a recent log deleted by age, so each session keeps the facts set once as
/// plain columns, which outlive the events that set them and do not change with the reducer's
/// serde form (`reducer::SessionBase`). `STATE_FORMAT` 6 fills them for existing rows.
const V3: &str = "
-- 1 once retention deleted any of the session's events: a rebuild then starts it from the
-- columns below and replays its kept events on top.
ALTER TABLE sessions ADD COLUMN events_trimmed INTEGER NOT NULL DEFAULT 0;
-- When Nakama stored the session's end, while it is Ended: retention counts from here, so a
-- producer's clock cannot shorten it.
ALTER TABLE sessions ADD COLUMN ended_seen_us INTEGER;
-- The newest event's kind, as on the wire (`turn.started`).
ALTER TABLE sessions ADD COLUMN last_event_kind TEXT;
-- When the session ended, by its end event, while it is Ended, and why.
ALTER TABLE sessions ADD COLUMN ended_at_us INTEGER;
ALTER TABLE sessions ADD COLUMN end_reason TEXT;
-- The reporting tool, as JSON in the wire format (nakama_schema::ReportingTool).
ALTER TABLE sessions ADD COLUMN tool TEXT;
ALTER TABLE sessions ADD COLUMN pid INTEGER;
ALTER TABLE sessions ADD COLUMN title TEXT;
ALTER TABLE sessions ADD COLUMN host_title TEXT;
ALTER TABLE sessions ADD COLUMN cwd TEXT;
ALTER TABLE sessions ADD COLUMN project_dir TEXT;
ALTER TABLE sessions ADD COLUMN start_cwd TEXT;
ALTER TABLE sessions ADD COLUMN host_session_id TEXT;
ALTER TABLE sessions ADD COLUMN start_source TEXT;
-- The producer's parent session, as JSON in the wire format (nakama_schema::SessionKey).
ALTER TABLE sessions ADD COLUMN parent_session TEXT;
ALTER TABLE sessions ADD COLUMN transcript_path TEXT;
ALTER TABLE sessions ADD COLUMN inbox_socket TEXT;
ALTER TABLE sessions ADD COLUMN permission_mode TEXT;
ALTER TABLE sessions ADD COLUMN effort TEXT;
ALTER TABLE sessions ADD COLUMN last_prompt_preview TEXT;
ALTER TABLE sessions ADD COLUMN last_message_preview TEXT;
-- JSON arrays of objects: the host sessions this session started (host_session_id, title,
-- at_us), every host session id it reported with its first report (host_session_id, at_us,
-- precedence), and the folders it worked in (folder, last_us, last_precedence, and run_us and
-- run_precedence when the current run worked there).
ALTER TABLE sessions ADD COLUMN child_sessions TEXT;
ALTER TABLE sessions ADD COLUMN host_reports TEXT;
ALTER TABLE sessions ADD COLUMN cwds TEXT;

-- The host session index is looked up by session when retention deletes one.
CREATE INDEX session_hosts_by_session ON session_hosts (source, session_id);
CREATE INDEX session_children_by_session ON session_children (source, session_id);

-- The host session ids deleted sessions reported, with their first report: a host session's
-- owner is the session that reported it first over all history, deleted or not. Kept while the
-- host session holds another session; not derived from events, so a rebuild keeps it.
CREATE TABLE deleted_host_reports (
    host_session_id  TEXT    NOT NULL,
    source           TEXT    NOT NULL,
    session_id       TEXT    NOT NULL,
    first_us         INTEGER NOT NULL,
    first_precedence INTEGER NOT NULL,
    PRIMARY KEY (host_session_id, source, session_id)
) STRICT, WITHOUT ROWID;
";

/// Version 4: projects pinned on Home (PRD 07 FR-5b, `store::pins`).
const V4: &str = "
-- The first pinned first: seq orders them, and a project pinned again after an unpin goes last.
-- Keyed by the project folder as Home groups sessions by it. Set by the user, not derived from
-- events, so a rebuild keeps them, and retention never deletes them.
CREATE TABLE pinned_projects (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    project      TEXT    NOT NULL UNIQUE,
    pinned_at_us INTEGER NOT NULL
) STRICT;
";

/// The store's migrations, oldest first.
pub(super) const MIGRATIONS: &[&str] = &[V1, V2, V3, V4];

/// The database version this build writes: the number of migrations.
#[must_use]
pub fn latest_version() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}

/// The database's version (`user_version`); 0 for a new database.
pub(super) fn version(conn: &Connection) -> Result<u32, StoreError> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    // A negative user_version was not written by Nakama; treat it as newer than anything known.
    Ok(u32::try_from(version).unwrap_or(u32::MAX))
}

/// Brings the database up to the last of `migrations`. A database newer than that is refused,
/// since this build cannot know what changed.
///
/// Each step re-reads the version inside its write transaction, so when two connections open a
/// new database at once, the second skips the steps the first already applied.
pub(super) fn run(conn: &mut Connection, migrations: &[&str]) -> Result<(), StoreError> {
    let latest = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    // Read without a lock first, so opening a current database never waits for a writer.
    let current = version(conn)?;
    check_not_newer(current, latest)?;
    for (version, sql) in (1..=latest)
        .zip(migrations)
        .filter(|(version, _)| *version > current)
    {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let applied = self::version(&tx)?;
        check_not_newer(applied, latest)?;
        if applied >= version {
            continue;
        }
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

fn check_not_newer(found: u32, supported: u32) -> Result<(), StoreError> {
    if found > supported {
        return Err(StoreError::NewerDatabase { found, supported });
    }
    Ok(())
}
