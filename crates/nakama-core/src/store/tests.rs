//! Store tests: deduplication (PRD 03 AC-4), replay of a fixture day (AC-3), migrations, and
//! the transaction and storage guarantees. Every test uses an in-memory or temporary database.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use nakama_schema::{
    AttentionRequest, AttentionRequested, EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent,
    SessionKey, Source, Timestamp, TurnFinished, TurnStarted,
};
use rusqlite::Connection;

use super::{
    DATA_DIR, DATABASE_FILE, STATE_FORMAT, Store, StoreError, append_in, default_path,
    latest_version, migrations, source_name, status_name,
};
use crate::reducer::{Status, reduce, replay};

/// A day of synthetic traffic from five sessions, in arrival order: a permission, an ended and
/// resumed session, a question, parallel calls, sub-agents and a plan, an end-of-turn question, a
/// session first seen mid-turn, a failed turn, a background job, an OpenCode session, late
/// deliveries and three retried (duplicate) events. `beta` comes from a helper that sends the
/// project folder and runs `cd apps/desktop`; the others come from an older helper that does not.
const FIXTURE_DAY: &str = include_str!("fixtures/day.ndjson");

fn fixture_day() -> Vec<SessionEvent> {
    FIXTURE_DAY
        .lines()
        .map(|line| serde_json::from_str(line).expect("fixture event"))
        .collect()
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn event(id: &str, micros: u64, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: key("s1"),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/work/project".to_owned()),
        project_dir: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn prompt(id: &str, micros: u64) -> SessionEvent {
    event(id, micros, EventBody::TurnStarted(TurnStarted::default()))
}

fn finished(id: &str, micros: u64) -> SessionEvent {
    event(
        id,
        micros,
        EventBody::TurnFinished(TurnFinished {
            last_message_preview: Some("Done.".to_owned()),
        }),
    )
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
}

/// Every column of every row of `sessions`, as text, in key order.
fn session_rows(conn: &Connection) -> Vec<Vec<String>> {
    let mut statement = conn
        .prepare(
            "SELECT source, session_id, status, status_since_us, first_event_at_us,
                    last_event_at_us, state
             FROM sessions ORDER BY source, session_id",
        )
        .expect("prepare");
    statement
        .query_map([], |row| {
            (0..7)
                .map(|column| {
                    let value: rusqlite::types::Value = row.get(column)?;
                    Ok(format!("{value:?}"))
                })
                .collect()
        })
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

fn temp_db() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join(DATABASE_FILE);
    (dir, path)
}

// --- Deduplication (AC-4) ---

#[test]
fn duplicate_id_is_stored_once_and_applied_once() {
    let mut store = Store::open_in_memory().expect("open");
    let first = prompt("e1", 1_000);

    let state = store.append(&first).expect("append").expect("applied");
    assert_eq!(state.status(), Status::Working);
    assert_eq!(store.append(&first).expect("append again"), None);

    // The same id with other content, even for another session, is still a duplicate: the first
    // one stored wins.
    let mut impostor = finished("e1", 2_000);
    impostor.session = key("s2");
    assert_eq!(store.append(&impostor).expect("append impostor"), None);
    assert_eq!(store.session(&key("s2")).expect("session"), None);

    assert_eq!(count(&store, "events"), 1);
    assert_eq!(
        store.events(&key("s1")).expect("events"),
        vec![first.clone()]
    );
    let stored = store.session(&key("s1")).expect("session").expect("stored");
    assert_eq!(stored, reduce(None, &first));
    assert_eq!(stored.status(), Status::Working);
}

#[test]
fn duplicate_within_one_batch_is_applied_once() {
    let mut store = Store::open_in_memory().expect("open");
    let events = [
        prompt("e1", 1_000),
        prompt("e1", 1_000),
        finished("e2", 2_000),
    ];

    let changed = store.append_all(&events).expect("append_all");

    assert_eq!(count(&store, "events"), 2);
    assert_eq!(changed.len(), 1, "one state per changed session");
    let expected = replay([&events[0], &events[2]]).expect("state");
    assert_eq!(changed[0], expected);
    assert_eq!(store.session(&key("s1")).expect("session"), Some(expected));
}

// --- Replay (AC-3, FR-6) ---

#[test]
fn replaying_a_fixture_day_reproduces_sessions_exactly() {
    let (_dir, path) = temp_db();
    let events = fixture_day();
    let mut store = Store::open(&path).expect("open");
    // Mix single appends and batches, as the socket server will.
    let (singles, batched) = events.split_at(events.len() / 2);
    for event in singles {
        store.append(event).expect("append");
    }
    for batch in batched.chunks(5) {
        store.append_all(batch).expect("append_all");
    }
    assert_eq!(count(&store, "events"), 45, "48 lines, 3 duplicates");

    let stored_rows = session_rows(&store.conn);
    let stored = store.sessions().expect("sessions");
    assert_eq!(stored.len(), 5);

    // In memory, without writing.
    assert_eq!(store.replay().expect("replay"), stored);

    // Rewriting the table gives the same rows, byte for byte.
    store.rebuild().expect("rebuild");
    assert_eq!(session_rows(&store.conn), stored_rows);

    // And so does a fresh database fed the stored events in stored order.
    let mut fresh = Store::open_in_memory().expect("open");
    for state in &stored {
        fresh
            .append_all(&store.events(state.key()).expect("events"))
            .expect("append_all");
    }
    assert_eq!(session_rows(&fresh.conn), stored_rows);

    // The state survives closing and reopening the database.
    drop(store);
    let reopened = Store::open(&path).expect("reopen");
    assert_eq!(reopened.sessions().expect("sessions"), stored);
    assert_eq!(session_rows(&reopened.conn), stored_rows);
}

#[test]
fn fixture_day_ends_in_the_expected_states() {
    let mut store = Store::open_in_memory().expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let session = |source, id: &str| {
        store
            .session(&SessionKey {
                source,
                id: id.to_owned(),
            })
            .expect("session")
            .expect("stored")
    };

    let alpha = session(Source::ClaudeCode, "alpha");
    assert_eq!(alpha.status(), Status::Idle, "resumed after it ended");
    assert_eq!(alpha.facts().pid.get(), Some(&41_077));

    let beta = session(Source::ClaudeCode, "beta");
    assert_eq!(beta.status(), Status::NeedsYou, "end-of-turn question");
    assert!(
        beta.attention()
            .is_some_and(crate::reducer::Attention::is_end_of_turn)
    );
    assert_eq!(beta.facts().running_subagents().count(), 0);
    assert_eq!(
        beta.facts().project_dir.get().map(String::as_str),
        Some("/work/beta")
    );
    assert_eq!(
        beta.facts().cwd.get().map(String::as_str),
        Some("/work/beta/apps/desktop"),
        "the working directory follows `cd`; the project folder does not"
    );
    assert_eq!(alpha.facts().project_dir.get(), None, "an older helper");
    assert_eq!(
        alpha.facts().start_cwd.get().map(String::as_str),
        Some("/work/alpha")
    );

    let gamma = session(Source::ClaudeCode, "gamma");
    assert_eq!(gamma.status(), Status::Idle);
    assert!(gamma.error().is_some(), "failed turn");

    let delta = session(Source::ClaudeCode, "delta");
    assert_eq!(delta.status(), Status::Working);
    assert_eq!(
        delta
            .running_tool()
            .and_then(|tool| tool.tool_use_id.as_deref()),
        Some("d2"),
        "the late tool.finished of d1 does not end d2"
    );
    assert_eq!(
        delta.facts().title.get().map(String::as_str),
        Some("Nightly build")
    );

    assert_eq!(session(Source::OpenCode, "omega").status(), Status::Ended);
}

#[test]
fn sessions_are_listed_most_recently_active_first() {
    let mut store = Store::open_in_memory().expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let listed: Vec<_> = store
        .sessions()
        .expect("sessions")
        .iter()
        .map(|state| state.key().id.clone())
        .collect();
    assert_eq!(listed, ["alpha", "omega", "delta", "gamma", "beta"]);
}

// --- Stored state format ---

/// The fixture day's `sessions` rows as they are stored: each row's columns on one line, then its
/// state JSON exactly as written. A change to the reducer state's serde form shows up here.
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/store/fixtures/day.sessions.golden"
);

fn golden_text(conn: &Connection) -> String {
    let mut text = String::new();
    for row in session_rows(conn) {
        let (state, columns) = row.split_last().expect("columns");
        let state: String = serde_json::from_str(
            state
                .strip_prefix("Text(")
                .and_then(|state| state.strip_suffix(')'))
                .expect("state is text"),
        )
        .expect("debug-quoted text");
        for line in [columns.join(" "), state] {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

#[test]
fn stored_sessions_match_the_golden_file() {
    // If this fails because the reducer's state changed shape on purpose, bump STATE_FORMAT so
    // existing databases rebuild their sessions, then regenerate the file with
    // `NAKAMA_UPDATE_GOLDEN=1 cargo test -p nakama-core stored_sessions_match_the_golden_file`.
    let mut store = Store::open_in_memory().expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let actual = golden_text(&store.conn);
    if std::env::var_os("NAKAMA_UPDATE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &actual).expect("write golden file");
    }
    let expected = std::fs::read_to_string(GOLDEN).expect("golden file");
    assert!(
        actual == expected,
        "stored sessions differ from {GOLDEN} (STATE_FORMAT is {STATE_FORMAT}); see the comment \
         in this test.\n--- actual ---\n{actual}"
    );
}

fn stored_state_format(conn: &Connection) -> Option<i64> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'state_format'",
        [],
        |row| row.get(0),
    )
    .ok()
}

#[test]
fn sessions_in_another_state_format_are_rebuilt_at_open() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
    store.append_all(&fixture_day()).expect("append_all");
    let rows = session_rows(&store.conn);
    drop(store);

    // Sessions written in an older format (here: unreadable, and one missing), and a database
    // that recorded no format at all, are both rebuilt from the events.
    for stale in [
        "UPDATE meta SET value = value - 1 WHERE key = 'state_format'",
        "DELETE FROM meta WHERE key = 'state_format'",
    ] {
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch(&format!(
            "{stale};
             UPDATE sessions SET state = '{{\"older\":true}}';
             DELETE FROM sessions WHERE session_id = 'beta';"
        ))
        .expect("make stale");
        drop(conn);

        let store = Store::open(&path).expect("reopen");
        assert_eq!(session_rows(&store.conn), rows, "after: {stale}");
        assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
    }
}

/// A database from before the project folder was tracked (`STATE_FORMAT` 2): its sessions have no
/// `project_dir` or `start_cwd`, and are rebuilt with them at open.
#[test]
fn sessions_from_before_the_project_folder_are_rebuilt_with_it() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let rows = session_rows(&store.conn);
    drop(store);

    let conn = Connection::open(&path).expect("open");
    conn.execute("UPDATE meta SET value = 2 WHERE key = 'state_format'", [])
        .expect("older format");
    let states: Vec<(String, String)> = conn
        .prepare("SELECT session_id, state FROM sessions")
        .expect("prepare")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows");
    for (id, state) in states {
        let mut state: serde_json::Value = serde_json::from_str(&state).expect("state");
        let facts = state["facts"].as_object_mut().expect("facts");
        assert!(facts.remove("project_dir").is_some() && facts.remove("start_cwd").is_some());
        conn.execute(
            "UPDATE sessions SET state = ?1 WHERE session_id = ?2",
            [state.to_string(), id],
        )
        .expect("write the older state");
    }
    drop(conn);

    let store = Store::open(&path).expect("reopen");
    assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
    assert_eq!(session_rows(&store.conn), rows);
    let beta = store.session(&key("beta")).expect("read").expect("stored");
    assert_eq!(
        beta.facts().project_dir.get().map(String::as_str),
        Some("/work/beta")
    );
}

#[test]
fn sessions_in_the_current_state_format_are_not_rebuilt() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    store
        .conn
        .execute("DELETE FROM sessions", [])
        .expect("delete");
    drop(store);

    let store = Store::open(&path).expect("reopen");
    assert_eq!(count(&store, "sessions"), 0, "opening does not replay");
}

#[test]
fn a_failed_append_saves_nothing() {
    let mut store = Store::open_in_memory().expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    store
        .conn
        .execute("UPDATE sessions SET state = 'not json'", [])
        .expect("corrupt");

    let error = store
        .append(&finished("e2", 2_000))
        .expect_err("corrupt state");
    assert!(matches!(error, StoreError::Json(_)), "{error}");
    assert_eq!(count(&store, "events"), 1, "the event was rolled back");

    let error = store
        .append_all(&[prompt("e3", 3_000), finished("e4", 4_000)])
        .expect_err("corrupt state");
    assert!(matches!(error, StoreError::Json(_)), "{error}");
    assert_eq!(
        count(&store, "events"),
        1,
        "the whole batch was rolled back"
    );
}

#[test]
fn events_are_append_only() {
    let mut store = Store::open_in_memory().expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    let error = store
        .conn
        .execute("UPDATE events SET kind = 'turn.finished'", [])
        .expect_err("update refused");
    assert!(error.to_string().contains("append-only"), "{error}");
    assert_eq!(
        store.events(&key("s1")).expect("events"),
        vec![prompt("e1", 1_000)]
    );
}

#[test]
fn long_fields_are_stored_whole() {
    // Spec question Q30: nothing is rejected for its size.
    let mut store = Store::open_in_memory().expect("open");
    let long = "x".repeat(4 * 1024 * 1024);
    let event = event(
        "e1",
        1_000,
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: Some(long.clone()),
                message: None,
            },
        }),
    );

    store.append(&event).expect("append");

    assert_eq!(store.events(&key("s1")).expect("events"), vec![event]);
    let state = store.session(&key("s1")).expect("session").expect("stored");
    let attention = state.attention().expect("needs you");
    assert!(matches!(
        &attention.request,
        AttentionRequest::Permission { summary: Some(summary), .. } if *summary == long
    ));
}

#[test]
fn the_data_directory_is_private_to_the_user() {
    let dir = tempfile::tempdir().expect("temp dir");
    let data = dir
        .path()
        .join("Application Support")
        .join("dev.atlow.nakama");
    Store::open(&data.join(DATABASE_FILE)).expect("open");
    for created in [data.as_path(), data.parent().expect("parent")] {
        let mode = std::fs::metadata(created)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{}", created.display());
    }
}

#[test]
fn the_default_path_is_in_application_support() {
    // Only the path is checked; nothing is opened there.
    let path = default_path().expect("home directory");
    assert!(path.ends_with(Path::new(DATA_DIR).join(DATABASE_FILE)));
    assert_eq!(
        DATA_DIR, "Library/Application Support/dev.atlow.nakama",
        "spec question Q6"
    );
}

#[test]
fn stored_names_match_the_wire_and_serde_forms() {
    for source in [Source::ClaudeCode, Source::OpenCode] {
        assert_eq!(
            serde_json::to_value(source).expect("json"),
            source_name(source)
        );
    }
    for status in [
        Status::Idle,
        Status::Working,
        Status::NeedsYou,
        Status::Ended,
    ] {
        assert_eq!(
            serde_json::to_value(status).expect("json"),
            status_name(status)
        );
    }
}

#[test]
fn the_store_can_move_to_another_thread() {
    fn assert_send<T: Send>() {}
    assert_send::<Store>();
}

// --- Migrations ---

#[test]
fn migrations_run_on_an_empty_database() {
    let (_dir, path) = temp_db();
    let store = Store::open(&path).expect("open");
    assert_eq!(
        migrations::version(&store.conn).expect("version"),
        latest_version()
    );
    assert_eq!(count(&store, "events"), 0);
    assert_eq!(count(&store, "sessions"), 0);
    let journal: String = store
        .conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .expect("journal mode");
    assert_eq!(journal, "wal");
}

#[test]
fn a_new_database_uses_incremental_auto_vacuum() {
    // auto_vacuum is fixed when the file is created, so ING-6 can only shrink the file with
    // incremental_vacuum if the store set it up front.
    let (_dir, path) = temp_db();
    let store = Store::open(&path).expect("open");
    let pragma = |name: &str| -> i64 {
        store
            .conn
            .pragma_query_value(None, name, |row| row.get(0))
            .expect(name)
    };
    assert_eq!(pragma("auto_vacuum"), 2, "INCREMENTAL");
    assert_eq!(pragma("wal_autocheckpoint"), 1000, "the default");
    drop(store);
    let reopened = Store::open(&path).expect("reopen");
    let mode: i64 = reopened
        .conn
        .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
        .expect("auto_vacuum");
    assert_eq!(mode, 2, "kept after reopening");
}

#[test]
fn reopening_a_current_database_keeps_its_data() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    drop(store);

    let mut store = Store::open(&path).expect("reopen");
    assert_eq!(
        migrations::version(&store.conn).expect("version"),
        latest_version()
    );
    assert_eq!(store.append(&prompt("e1", 1_000)).expect("append"), None);
    assert_eq!(count(&store, "events"), 1);
}

#[test]
fn migrations_run_on_a_previous_version_database() {
    // The runner, with a two-step history: a database at version 1 with data is brought to
    // version 2, and only the new step runs.
    let first = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);";
    let second = "ALTER TABLE notes ADD COLUMN author TEXT NOT NULL DEFAULT 'nakama';";
    let mut conn = Connection::open_in_memory().expect("open");
    migrations::run(&mut conn, &[first]).expect("version 1");
    conn.execute("INSERT INTO notes (body) VALUES ('kept')", [])
        .expect("insert");

    migrations::run(&mut conn, &[first, second]).expect("version 2");

    assert_eq!(migrations::version(&conn).expect("version"), 2);
    let row: (String, String) = conn
        .query_row("SELECT body, author FROM notes", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("row");
    assert_eq!(row, ("kept".to_owned(), "nakama".to_owned()));
}

#[test]
fn every_real_migration_applies_on_top_of_the_one_before() {
    // The store's own history, one version at a time, from an empty database.
    let mut conn = Connection::open_in_memory().expect("open");
    for version in 1..=migrations::MIGRATIONS.len() {
        migrations::run(&mut conn, &migrations::MIGRATIONS[..version]).expect("migrate");
        assert_eq!(
            migrations::version(&conn).expect("version") as usize,
            version
        );
    }
}

#[test]
fn a_failed_migration_leaves_the_previous_version() {
    let first = "CREATE TABLE notes (id INTEGER PRIMARY KEY);";
    let broken = "CREATE TABLE more (id INTEGER PRIMARY KEY); CREATE TABLE notes (id INTEGER);";
    let mut conn = Connection::open_in_memory().expect("open");
    migrations::run(&mut conn, &[first]).expect("version 1");

    let error = migrations::run(&mut conn, &[first, broken]).expect_err("broken migration");
    assert!(matches!(error, StoreError::Sqlite(_)), "{error}");

    assert_eq!(migrations::version(&conn).expect("version"), 1);
    let more: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name = 'more'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(more, 0, "the partial migration was rolled back");
}

#[test]
fn a_newer_database_is_refused() {
    let (_dir, path) = temp_db();
    drop(Store::open(&path).expect("open"));
    let newer = latest_version() + 1;
    Connection::open(&path)
        .expect("open")
        .pragma_update(None, "user_version", newer)
        .expect("set version");

    let error = Store::open(&path).expect_err("newer database");
    assert!(
        matches!(error, StoreError::NewerDatabase { found, supported } if found == newer && supported == latest_version()),
        "{error}"
    );
}

// --- Concurrency ---

#[test]
fn connections_opening_a_new_database_at_once_all_succeed() {
    // Switching a new file to WAL can return SQLITE_BUSY without waiting while another
    // connection opens it, so the store retries it. Each migration step re-reads the version
    // under the write lock, so only one connection creates the tables and the others skip that
    // step. Under CPU load this failed about 1 run in 10 before the retry.
    for _ in 0..10 {
        let (_dir, path) = temp_db();
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let openers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        Store::open(&path)
                            .map(|store| migrations::version(&store.conn).expect("version"))
                    })
                })
                .collect();
            for opener in openers {
                let version = opener.join().expect("thread").expect("open");
                assert_eq!(version, latest_version());
            }
        });
        let conn = Connection::open(&path).expect("open");
        let auto_vacuum: i64 = conn
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .expect("auto_vacuum");
        assert_eq!(
            auto_vacuum, 2,
            "INCREMENTAL, whichever connection created the file"
        );
    }
}

#[test]
fn a_reader_sees_committed_state_while_an_append_is_in_progress() {
    // ING-3 writes through one connection while ING-4 reads through another (WAL).
    let (_dir, path) = temp_db();
    let mut writer = Store::open(&path).expect("open writer");
    writer.append(&prompt("e1", 1_000)).expect("append");

    let tx = writer.write().expect("begin");
    append_in(&tx, &finished("e2", 2_000)).expect("append in progress");

    let started = std::time::Instant::now();
    let reader = Store::open(&path).expect("open reader while the write lock is held");
    let before = reader.session(&key("s1")).expect("read").expect("stored");
    assert!(
        started.elapsed() < super::BUSY_TIMEOUT / 2,
        "the reader did not wait for the writer"
    );
    assert_eq!(
        before.status(),
        Status::Working,
        "uncommitted append not visible"
    );
    assert_eq!(reader.events(&key("s1")).expect("events").len(), 1);

    tx.commit().expect("commit");

    let after = reader.session(&key("s1")).expect("read").expect("stored");
    assert_eq!(after.status(), Status::Idle);
    assert_eq!(reader.events(&key("s1")).expect("events").len(), 2);
}
