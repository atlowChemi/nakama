//! The SQLite store (PRD 03 FR-4a to FR-6): an append-only `events` log and a `sessions` table
//! with each session's current reducer state.
//!
//! [`Store::append`] stores an event, drops it if its id is already stored (FR-5), applies the
//! [reducer](crate::reducer) and saves the session's new state, all in one transaction: either
//! the event and its effect are both saved, or neither is.
//!
//! The `sessions` row is the source of truth; the events are a recent log, for ordering,
//! deduplication and repair, that retention deletes by age (FR-5 to FR-7, spec question Q32,
//! [`crate::retention`]). Each row keeps the facts set once (title, working directory, project
//! folder, host session, parent, start time, transcript path) as plain columns
//! ([`SessionBase`](crate::reducer::SessionBase)), which outlive the events that set them.
//!
//! Session state can be rebuilt by replaying the kept events (FR-6). Replay applies them in the
//! order they were stored, which is the order they were first applied in. A session whose events
//! are all kept is replayed from nothing, so its state comes out exactly as stored, including
//! [`SessionState::status_since`], the one field that depends on arrival order. A session whose
//! oldest events retention deleted (`events_trimmed`) starts from its stored facts instead, and
//! its kept events are replayed on top: it keeps its facts, and its status when it was active
//! within the event window. The host session index keeps such a session's rows too.
//!
//! The `sessions` table stores the reducer's state in its serde form, tagged with
//! [`STATE_FORMAT`]. When the store opens a database whose sessions were written in another format,
//! it rebuilds them that way.
//!
//! Nothing is rejected for its size (spec question Q30): an event is stored whole, however long
//! its fields are.
//!
//! What the events cannot say comes through an [`Intake`]: the app that launched each session's
//! process, resolved once per process and kept with the session ([`SessionState::launch`]), and
//! the ignore list, whose sessions' events are dropped before they are stored
//! ([`crate::ignore`]). [`Store::append`] and [`Store::append_all`] use none ([`NoIntake`]); the
//! ingest server passes its own to [`Store::append_all_with`]. The launch is not in the events, so
//! a replay or rebuild carries each session's over from its stored row. So does when the user last
//! saw each session ([`Store::mark_seen`], PRD 03 FR-18b), and, for a session whose events were
//! trimmed, when its agent last posted a message and when the user last answered one.
//!
//! Sessions started from another one are linked to it through the host app's session ids
//! ([`links`]): the link is part of the same transaction as the event that completes it, and
//! replay links them the same way.
//!
//! The store owns one SQLite connection and is not `Sync`; the ingest server (ING-3) serializes
//! access to it.

mod base;
mod folders;
mod intake;
mod links;
mod migrations;
mod pins;
mod prune;
mod seen;

#[cfg(test)]
mod tests;

pub use folders::{FOLDERS_FILE, FolderMemory};
pub use intake::{Intake, NoIntake};
pub use migrations::latest_version;
pub use pins::PinnedProject;
pub use prune::VacuumStep;

/// The SQL that limits retention to the sources this build knows, for a test that checks it
/// names them all.
#[cfg(test)]
pub(crate) const KNOWN_SOURCES_FOR_TESTS: &str = prune::KNOWN_SOURCES;

use base::save_session;

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nakama_schema::{SessionEvent, SessionKey, Source, Timestamp};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::reducer::{SessionState, Status, reduce};

/// Nakama's support directory, relative to the home directory (spec question Q6): the database,
/// backups and logs live here.
pub const DATA_DIR: &str = "Library/Application Support/dev.atlow.nakama";

/// The database's file name inside [`DATA_DIR`].
pub const DATABASE_FILE: &str = "nakama.db";

/// The version of the serde form of [`SessionState`] stored in `sessions.state`.
///
/// Bump it whenever that form changes (a field of the reducer's state added, renamed or retyped),
/// and regenerate the golden file `store/fixtures/day.sessions.golden` (see the store tests). The
/// store then rebuilds `sessions` from `events` the first time it opens an older database.
///
/// - 2: `last_event` (ING-4).
/// - 3: the `project_dir` and `start_cwd` facts.
/// - 4: the `host_session_id`, `host_title`, `child_sessions`, `start_source` and `host_link`
///   facts. The rebuild also fills the host session index (`session_hosts`, `session_children`).
/// - 5: the `cwds` fact. It was written as 4 in parallel with the facts above, so 5 makes a
///   database written by either rebuild.
/// - 6: the plain fact columns (migration 3, ING-6), filled for every existing session.
/// - 7: attention as a set of open waits, tied to their calls (HKH-3): the kept requests, each
///   call's sub-agent and signature, sub-agents' marks and MCP dialogs.
/// - 8: the `plan_changes` fact (HKH-4).
/// - 9: the `subagents` fact as each sub-agent's start and stop and the newest background list
///   (HKH-6).
/// - 10: each call's `answered` (HKH-9) and sub-agents' `background` mark; requests tied to a
///   later call only within the look-ahead.
/// - 11: when the agent last posted a message, the newest event that answered one, and when the
///   user last saw the session (ING-8, PRD 03 FR-18b). A rebuild from an older format counts every
///   session as seen then.
/// - 12: each process's newest event and the process an end ended, so another process's newer
///   event revives a session whose resume Nakama missed. Rebuilding revives such sessions.
pub const STATE_FORMAT: i64 = 12;

/// How long a statement waits for a lock held by another connection before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Nakama's support directory, `~/Library/Application Support/dev.atlow.nakama`. `None` when the
/// home directory is unknown.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(DATA_DIR))
}

/// Where the database lives by default: [`DATABASE_FILE`] in [`data_dir`].
#[must_use]
pub fn default_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join(DATABASE_FILE))
}

/// What the store reads the time from: [`Timestamp::now`], or a fake clock in tests.
pub type Clock = std::sync::Arc<dyn Fn() -> Timestamp + Send + Sync>;

/// The event log and current session state, in one SQLite database.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    clock: StoreClock,
}

/// The store's [`Clock`], in a type that can be `Debug`.
struct StoreClock(Clock);

impl fmt::Debug for StoreClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Clock")
    }
}

impl Store {
    /// Opens the database at `path`, creating it and any missing parent directories (mode 0700,
    /// so only the user can read Nakama's data), and brings its schema up to date.
    ///
    /// # Errors
    ///
    /// When the directory or database cannot be created or opened, when a migration fails, or
    /// when the database was written by a newer Nakama ([`StoreError::NewerDatabase`]).
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            create_private_dir(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Must come before anything writes the new file: SQLite fixes auto_vacuum when it
        // creates the database, and later needs a full VACUUM to change it.
        set_auto_vacuum(&conn)?;
        // WAL with the default wal_autocheckpoint (1,000 pages). WAL is a property of the file,
        // so it is only switched on once; asking again would wait for another writer's lock.
        // The switch returns SQLITE_BUSY without calling the busy handler while another
        // connection is opening the same new file, so it is retried here.
        retry_busy(|| {
            let mode: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
            if mode.eq_ignore_ascii_case("wal") {
                return Ok(());
            }
            let mode: String =
                conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
            if mode.eq_ignore_ascii_case("wal") {
                Ok(())
            } else {
                Err(StoreError::JournalMode(mode))
            }
        })?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    /// Opens a new database in memory, for tests and tools.
    ///
    /// # Errors
    ///
    /// When SQLite cannot create it or a migration fails.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        set_auto_vacuum(&conn)?;
        Self::init(conn)
    }

    fn init(mut conn: Connection) -> Result<Self, StoreError> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Both steps re-check their work under the write lock, so retrying them after
        // SQLITE_BUSY is safe.
        retry_busy(|| migrations::run(&mut conn, migrations::MIGRATIONS))?;
        let mut store = Self {
            conn,
            clock: StoreClock(std::sync::Arc::new(Timestamp::now)),
        };
        retry_busy(|| store.check_state_format())?;
        Ok(store)
    }

    /// Reads the time from `clock` instead of the system clock: when an event or an end is
    /// stored, which retention counts from. For tests.
    pub fn set_clock(&mut self, clock: Clock) {
        self.clock = StoreClock(clock);
    }

    fn now(&self) -> Timestamp {
        (self.clock.0)()
    }

    /// Rebuilds `sessions` when they were written in another [`STATE_FORMAT`], or by a build that
    /// did not record one.
    fn check_state_format(&mut self) -> Result<(), StoreError> {
        // Read without a lock first, so opening a current database never waits for a writer.
        if state_format(&self.conn)? == Some(STATE_FORMAT) {
            return Ok(());
        }
        let now = self.now();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let format = state_format(&tx)?;
        if format != Some(STATE_FORMAT) {
            // Written before Nakama recorded when the user saw a session: all count as seen now.
            let seen = format
                .is_none_or(|format| format < seen::SEEN_SINCE_FORMAT)
                .then_some(now);
            rebuild_in(&tx, now, seen)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Stores one event and applies it to its session, in one transaction.
    ///
    /// Returns the session's new state, or `None` when an event with the same id is already
    /// stored: a duplicate is neither stored nor applied again (FR-5).
    ///
    /// # Errors
    ///
    /// On a database or serialization error. Nothing is saved then.
    ///
    /// Sessions the event linked to it (children of a starting call) are saved too, but only the
    /// event's own session is returned; [`Store::append_all`] returns them all.
    pub fn append(&mut self, event: &SessionEvent) -> Result<Option<SessionState>, StoreError> {
        let now = self.now();
        let tx = self.write()?;
        let changed = append_in(&tx, event, now, &mut NoIntake)?;
        tx.commit()?;
        Ok(changed.into_iter().next())
    }

    /// Stores and applies several events in one transaction, such as the events of one batch.
    ///
    /// Returns the new state of each session the events changed, once per session, in the order
    /// the sessions were first changed, including sessions an event linked to another (whose
    /// newest event did not change). Duplicates are skipped as in [`Store::append`].
    ///
    /// # Errors
    ///
    /// On a database or serialization error. None of the events are saved then.
    pub fn append_all<'a>(
        &mut self,
        events: impl IntoIterator<Item = &'a SessionEvent>,
    ) -> Result<Vec<SessionState>, StoreError> {
        self.append_all_with(events, &mut NoIntake)
    }

    /// [`Store::append_all`], asking `intake` for each event's launching app and whether its
    /// session is ignored. An ignored session's event is neither stored nor applied.
    ///
    /// # Errors
    ///
    /// As [`Store::append_all`].
    pub fn append_all_with<'a>(
        &mut self,
        events: impl IntoIterator<Item = &'a SessionEvent>,
        intake: &mut dyn Intake,
    ) -> Result<Vec<SessionState>, StoreError> {
        let now = self.now();
        let tx = self.write()?;
        let mut changed: Vec<SessionState> = Vec::new();
        let mut index: HashMap<SessionKey, usize> = HashMap::new();
        for event in events {
            for state in append_in(&tx, event, now, intake)? {
                if let Some(&at) = index.get(state.key()) {
                    changed[at] = state;
                } else {
                    index.insert(state.key().clone(), changed.len());
                    changed.push(state);
                }
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The stored state of one session.
    ///
    /// # Errors
    ///
    /// On a database error, or when the stored state cannot be read.
    pub fn session(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
        load_session(&self.conn, key)
    }

    /// The stored state of every session, most recently active first.
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored state cannot be read.
    pub fn sessions(&self) -> Result<Vec<SessionState>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT state FROM sessions ORDER BY last_event_at_us DESC, source, session_id",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|state| Ok(serde_json::from_str(&state?)?))
            .collect()
    }

    /// One session's stored events, in the order they were stored.
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored event cannot be read.
    pub fn events(&self, key: &SessionKey) -> Result<Vec<SessionEvent>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT event FROM events WHERE source = ?1 AND session_id = ?2 ORDER BY seq",
        )?;
        let rows = statement.query_map(params![source_name(key.source), key.id], |row| {
            row.get::<_, String>(0)
        })?;
        rows.map(|event| Ok(serde_json::from_str(&event?)?))
            .collect()
    }

    /// Every session's state rebuilt from the kept events, on top of the stored facts of the
    /// sessions whose oldest events were deleted, without writing anything (FR-6). Ordered like
    /// [`Store::sessions`], and equal to it for every session whose events are all kept.
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored event cannot be read.
    pub fn replay(&self) -> Result<Vec<SessionState>, StoreError> {
        replay_in(&self.conn).map(|replayed| replayed.sessions)
    }

    /// Replaces the `sessions` table with the state replayed from the kept events ([`Store::replay`]), in one
    /// transaction that holds the write lock from the replay to the save. For a change of
    /// [`STATE_FORMAT`], and for recovery.
    ///
    /// # Errors
    ///
    /// On a database or serialization error. Nothing changes then.
    pub fn rebuild(&mut self) -> Result<(), StoreError> {
        let now = self.now();
        let tx = self.write()?;
        rebuild_in(&tx, now, None)?;
        tx.commit()?;
        Ok(())
    }

    /// A write transaction that takes the write lock up front, so it waits for another writer
    /// (up to the busy timeout) instead of failing when it first writes.
    fn write(&mut self) -> Result<Transaction<'_>, StoreError> {
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }
}

/// What a replay rebuilt: every session's state, ordered like [`Store::sessions`], the host
/// session index, and the sessions that started from their stored facts.
struct Replayed {
    sessions: Vec<SessionState>,
    index: links::MemoryIndex,
    trimmed: Vec<SessionKey>,
}

/// Rebuilds every session from the kept events (module docs): a session whose events were
/// trimmed starts from its stored facts and keeps its rows of the host session index.
fn replay_in(conn: &Connection) -> Result<Replayed, StoreError> {
    let mut index = links::MemoryIndex::default();
    let mut trimmed = Vec::new();
    for base in base::trimmed_bases(conn)? {
        trimmed.push(base.key.clone());
        index
            .sessions
            .insert(base.key.clone(), SessionState::from_base(&base));
    }
    let trimmed_hosts = index.load_trimmed(conn)?;
    index.load_deleted(conn)?;
    let mut statement = conn.prepare("SELECT event FROM events ORDER BY seq")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let event: SessionEvent = serde_json::from_str(&row.get::<_, String>(0)?)?;
        let before = index.sessions.remove(&event.session);
        let mut state = reduce(before.clone(), &event);
        let linked = links::link(&mut index, &event, before.as_ref(), &mut state)?;
        index.sessions.insert(event.session.clone(), state);
        for other in linked {
            index.sessions.insert(other.key().clone(), other);
        }
    }
    // No kept event may touch a trimmed session's host session again, so its links are set here,
    // from everything replayed.
    for host in &trimmed_hosts {
        index.relink(host)?;
    }
    let mut sessions: Vec<_> = std::mem::take(&mut index.sessions).into_values().collect();
    let mut launches = intake::stored_launches(conn)?;
    let mut seen = seen::stored_seen(conn)?;
    let mut unread_marks = seen::stored_unread_marks(conn)?;
    for state in &mut sessions {
        let key = (source_name(state.key().source), state.key().id.clone());
        if let Some(launch) = launches.remove(&key) {
            state.set_launch(Some(launch));
        }
        if let Some(at) = seen.remove(&key) {
            state.mark_seen(at);
        }
        if let Some(marks) = unread_marks.remove(&key) {
            state.restore_unread(marks.message, marks.answered);
        }
    }
    sessions.sort_by(|a, b| {
        b.last_event_at()
            .cmp(&a.last_event_at())
            .then_with(|| source_name(a.key().source).cmp(source_name(b.key().source)))
            .then_with(|| a.key().id.cmp(&b.key().id))
    });
    Ok(Replayed {
        sessions,
        index,
        trimmed,
    })
}

/// Rewrites `sessions` from the events and records the current [`STATE_FORMAT`]. A session still
/// Ended keeps when its end was stored; one ended before that was recorded counts from `now`.
/// With `seen`, every session counts as seen by the user then, unless it was seen later.
fn rebuild_in(
    tx: &Transaction<'_>,
    now: Timestamp,
    seen: Option<Timestamp>,
) -> Result<(), StoreError> {
    let Replayed {
        mut sessions,
        index,
        trimmed,
    } = replay_in(tx)?;
    if let Some(seen) = seen {
        for state in &mut sessions {
            state.mark_seen(seen);
        }
    }
    let seen: Vec<(String, String, i64)> = {
        let mut statement = tx.prepare(
            "SELECT source, session_id, ended_seen_us FROM sessions
             WHERE ended_seen_us IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    tx.execute("DELETE FROM sessions", [])?;
    for state in &sessions {
        save_session(tx, state, now)?;
    }
    for (source, id, ended_seen) in &seen {
        tx.execute(
            "UPDATE sessions SET ended_seen_us = ?3
             WHERE source = ?1 AND session_id = ?2 AND status = 'ended'",
            params![source, id, ended_seen],
        )?;
    }
    for key in &trimmed {
        base::mark_trimmed(tx, key)?;
    }
    index.save(tx)?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('state_format', ?1)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [STATE_FORMAT],
    )?;
    Ok(())
}

/// The [`STATE_FORMAT`] the stored sessions were written in, if one was recorded.
fn state_format(conn: &Connection) -> Result<Option<i64>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'state_format'",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

/// Stores `event` unless its id is stored already, then applies it, links it ([`links`]) and
/// saves every session that changed: the event's own first, then any it linked. Empty for a
/// duplicate.
///
/// Asks `intake` first: an event of an ignored session is dropped, and the session's launching app
/// is resolved when its process is new ([`intake::launch`]).
///
/// `now` is when it is stored. Retention ages the event by its timestamp, but never by one later
/// than `now`: an event a producer dated in the future still ages out.
fn append_in(
    tx: &Transaction<'_>,
    event: &SessionEvent,
    now: Timestamp,
    intake: &mut dyn Intake,
) -> Result<Vec<SessionState>, StoreError> {
    let before = load_session(tx, &event.session)?;
    // The folders first: they cost nothing, while a launcher may mean walking the process table.
    if intake.ignores_folders(&intake::folders(before.as_ref(), event)) {
        return Ok(Vec::new());
    }
    let launch = intake::launch(before.as_ref(), event, intake);
    if let Some(launcher) = launch.as_ref().and_then(|launch| launch.launcher.as_ref())
        && intake.ignores_launcher(launcher)
    {
        return Ok(Vec::new());
    }
    let inserted = tx.execute(
        "INSERT INTO events (id, source, session_id, timestamp_us, kind, event)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO NOTHING",
        params![
            event.id,
            source_name(event.session.source),
            event.session.id,
            micros(event.timestamp.min(now)),
            event.body.kind(),
            serde_json::to_string(event)?,
        ],
    )?;
    if inserted == 0 {
        return Ok(Vec::new());
    }
    let mut state = reduce(before.clone(), event);
    state.set_launch(launch);
    let linked = links::link(&mut links::SqlIndex(tx), event, before.as_ref(), &mut state)?;
    save_session(tx, &state, now)?;
    for other in &linked {
        save_session(tx, other, now)?;
    }
    let mut changed = Vec::with_capacity(1 + linked.len());
    changed.push(state);
    changed.extend(linked);
    Ok(changed)
}

fn load_session(conn: &Connection, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
    let state: Option<String> = conn
        .query_row(
            "SELECT state FROM sessions WHERE source = ?1 AND session_id = ?2",
            params![source_name(key.source), key.id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(state
        .map(|state| serde_json::from_str(&state))
        .transpose()?)
}

/// Runs `step` again while SQLite reports the database busy, with a short backoff, until
/// [`BUSY_TIMEOUT`] has passed.
///
/// The busy handler covers most statements, but a few return `SQLITE_BUSY` at once instead of
/// waiting, notably switching a new database to WAL while another connection opens it. `step`
/// must be safe to repeat.
fn retry_busy<T>(mut step: impl FnMut() -> Result<T, StoreError>) -> Result<T, StoreError> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    let mut pause = Duration::from_millis(1);
    loop {
        match step() {
            Err(StoreError::Sqlite(error)) if is_busy(&error) && Instant::now() < deadline => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}

/// Creates new databases with `auto_vacuum = INCREMENTAL`, so pages freed by retention (ING-6)
/// can be returned to the file system with `PRAGMA incremental_vacuum`. An existing database
/// keeps the mode it was created with.
fn set_auto_vacuum(conn: &Connection) -> Result<(), StoreError> {
    // Only a database with no pages yet can take it; skipping the others also keeps opening an
    // existing database free of locks.
    let pages: i64 = conn.pragma_query_value(None, "page_count", |row| row.get(0))?;
    if pages == 0 {
        conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    }
    Ok(())
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

/// A timestamp as an SQLite integer. Microseconds since 1970 fit an `i64` for the next 290,000
/// years; a larger value is stored as `i64::MAX` in the indexed columns, and kept exactly in the
/// event's JSON.
fn micros(timestamp: Timestamp) -> i64 {
    i64::try_from(timestamp.as_micros()).unwrap_or(i64::MAX)
}

/// The source as written on the wire (`claude-code`, `opencode`).
const fn source_name(source: Source) -> &'static str {
    match source {
        Source::ClaudeCode => "claude-code",
        Source::OpenCode => "opencode",
    }
}

/// The source named as [`source_name`] writes it; `None` for a name this build does not know.
fn source_from_name(name: &str) -> Option<Source> {
    match name {
        "claude-code" => Some(Source::ClaudeCode),
        "opencode" => Some(Source::OpenCode),
        _ => None,
    }
}

/// The status as stored in the `status` column, matching its serde form.
const fn status_name(status: Status) -> &'static str {
    match status {
        Status::Idle => "idle",
        Status::Working => "working",
        Status::NeedsYou => "needs_you",
        Status::Ended => "ended",
    }
}

/// Why the store failed.
#[derive(Debug)]
pub enum StoreError {
    /// SQLite failed.
    Sqlite(rusqlite::Error),
    /// An event or session state could not be written or read as JSON.
    Json(serde_json::Error),
    /// The data directory could not be created.
    Io(std::io::Error),
    /// SQLite would not switch the database to WAL; the mode it reported instead.
    JournalMode(String),
    /// The database was written by a newer Nakama, with a schema this build does not know.
    NewerDatabase {
        /// The database's version.
        found: u32,
        /// The newest version this build knows.
        supported: u32,
    },
    /// A project to pin is not an absolute folder path of a sane length (`pins::project_key`);
    /// the value as given.
    InvalidProject(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "database error: {error}"),
            Self::Json(error) => write!(f, "stored JSON error: {error}"),
            Self::Io(error) => write!(f, "data directory error: {error}"),
            Self::JournalMode(mode) => write!(f, "the database is in {mode} mode, not WAL"),
            Self::NewerDatabase { found, supported } => write!(
                f,
                "the database is version {found}, newer than this build supports ({supported})"
            ),
            Self::InvalidProject(project) => {
                write!(f, "not a project folder: {}", project.escape_debug())
            }
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::JournalMode(_) | Self::NewerDatabase { .. } | Self::InvalidProject(_) => None,
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
