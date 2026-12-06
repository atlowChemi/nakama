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
    DATA_DIR, DATABASE_FILE, NoIntake, STATE_FORMAT, Store, StoreError, append_in, default_path,
    latest_version, migrations, seen, source_name, status_name,
};
use crate::reducer::{Status, reduce, replay};

/// A day of synthetic traffic from nine sessions, in arrival order: a permission, an ended and
/// resumed session, a question, parallel calls, sub-agents and a plan, an end-of-turn question, a
/// session first seen mid-turn, a failed turn, a background job, an OpenCode session, late
/// deliveries and four retried (duplicate) events. `beta` comes from a helper that sends the
/// project folder and runs `cd apps/desktop`; `alpha` to `delta` come from an older helper that
/// does not. `lead` is a Claude Desktop session that starts `helper`, which reports before the
/// starting call arrives; `helper-2` is the same Desktop session after a `/clear`, first seen
/// after it; `nested` is a `claude -p` started from `helper`'s shell, which inherited its host
/// session id.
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
        host_session_id: None,
        host_title: None,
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
            ..TurnFinished::default()
        }),
    )
}

/// Every row of the host session index, as text, in key order.
fn index_rows(conn: &Connection) -> Vec<String> {
    let mut rows = Vec::new();
    for table in ["session_hosts", "session_children"] {
        let mut statement = conn
            .prepare(&format!(
                "SELECT host_session_id, source, session_id FROM {table} ORDER BY 1, 2, 3"
            ))
            .expect("prepare");
        let found = statement
            .query_map([], |row| {
                Ok(format!(
                    "{table} {} {} {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?
                ))
            })
            .expect("query");
        rows.extend(found.map(|row| row.expect("row")));
    }
    rows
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

/// [`session_rows`] without when the user saw each session, each state's keys in sorted order: a
/// rebuild from a format older than [`seen::SEEN_SINCE_FORMAT`] counts every session as seen at
/// open.
fn session_rows_unseen(conn: &Connection) -> Vec<Vec<String>> {
    let unseen = Connection::open_in_memory().expect("open");
    unseen
        .execute_batch(
            "CREATE TABLE sessions (source, session_id, status, status_since_us,
                                    first_event_at_us, last_event_at_us, state)",
        )
        .expect("create");
    let mut statement = conn
        .prepare(
            "SELECT source, session_id, status, status_since_us, first_event_at_us,
                    last_event_at_us, state
             FROM sessions",
        )
        .expect("prepare");
    let mut rows = statement.query([]).expect("query");
    while let Some(row) = rows.next().expect("row") {
        let mut state: serde_json::Value =
            serde_json::from_str(&row.get::<_, String>(6).expect("state")).expect("json");
        state.as_object_mut().expect("object").remove("seen");
        unseen
            .execute(
                "INSERT INTO sessions VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    row.get::<_, String>(0).expect("source"),
                    row.get::<_, String>(1).expect("id"),
                    row.get::<_, String>(2).expect("status"),
                    row.get::<_, i64>(3).expect("since"),
                    row.get::<_, i64>(4).expect("first"),
                    row.get::<_, i64>(5).expect("last"),
                    serde_json::to_string(&state).expect("json"),
                ],
            )
            .expect("insert");
    }
    session_rows(&unseen)
}

/// Whether every stored session counts as seen.
fn all_seen(store: &Store) -> bool {
    store
        .sessions()
        .expect("sessions")
        .iter()
        .all(|state| state.seen_at().is_some() && !state.unread())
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
    assert_eq!(count(&store, "events"), 53, "57 lines, 4 duplicates");

    let stored_rows = session_rows(&store.conn);
    let stored = store.sessions().expect("sessions");
    assert_eq!(stored.len(), 9);
    let stored_index = index_rows(&store.conn);
    assert_eq!(
        stored_index.len(),
        5,
        "four sessions report a host, one started"
    );

    // In memory, without writing.
    assert_eq!(store.replay().expect("replay"), stored);

    // Rewriting the table gives the same rows, byte for byte, and the same host session index.
    store.rebuild().expect("rebuild");
    assert_eq!(session_rows(&store.conn), stored_rows);
    assert_eq!(index_rows(&store.conn), stored_index);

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
            .is_some_and(|attention| attention.is_end_of_turn())
    );
    assert_eq!(beta.running_subagents().len(), 0);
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

    // Claude Desktop: `lead` started `helper` (which reported first) and, after a `/clear` in
    // the same Desktop session, `helper-2`.
    let lead = session(Source::ClaudeCode, "lead");
    assert_eq!(lead.title(), Some("Fix login bug"), "the Desktop title");
    assert_eq!(lead.parent(), None);
    for child in ["helper", "helper-2"] {
        let child = session(Source::ClaudeCode, child);
        assert_eq!(child.parent(), Some(lead.key()), "{:?}", child.key());
        assert_eq!(child.title(), Some("Write the docs"));
    }
    let nested = session(Source::ClaudeCode, "nested");
    assert!(nested.facts().host_link.nested);
    assert_eq!(
        nested.parent(),
        None,
        "an inherited host session id links nothing"
    );
    assert_eq!(alpha.title(), Some("Alpha"), "a reported title, no Desktop");
    assert_eq!(gamma.parent(), None);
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
    assert_eq!(
        listed,
        [
            "alpha", "omega", "delta", "nested", "helper-2", "lead", "helper", "gamma", "beta"
        ]
    );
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
    let rows = session_rows_unseen(&store.conn);
    drop(store);

    // Sessions written in an older format (here: unreadable, and one missing), and a database
    // that recorded no format at all, are both rebuilt from the events.
    for stale in [
        format!(
            "UPDATE meta SET value = {} WHERE key = 'state_format'",
            seen::SEEN_SINCE_FORMAT - 1
        ),
        "DELETE FROM meta WHERE key = 'state_format'".to_owned(),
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
        // Both predate recording when the user saw a session: every one counts as seen now.
        assert_eq!(session_rows_unseen(&store.conn), rows, "after: {stale}");
        assert!(all_seen(&store), "after: {stale}");
        assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
    }
}

/// A database `STATE_FORMAT` 11 left: an exit end that named no process, then events of a new
/// process whose `session.started` never arrived, stored as Ended. Opening it rebuilds the session
/// from its events, which revives it; the same rows in the current format are kept as they are.
#[test]
fn a_session_format_11_left_ended_after_a_missed_resume_is_revived_at_open() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    let exited = |mut end: SessionEvent| {
        end.pid = None;
        end
    };
    store
        .append_all(&[
            event(
                "e1",
                1_000,
                EventBody::SessionStarted(nakama_schema::SessionStarted::default()),
            ),
            exited(event(
                "e2",
                2_000,
                EventBody::SessionEnded(nakama_schema::SessionEnded {
                    reason: Some(crate::liveness::PROCESS_EXITED_REASON.to_owned()),
                }),
            )),
            SessionEvent {
                pid: Some(5151),
                ..prompt("e3", 3_000)
            },
        ])
        .expect("append_all");
    assert_eq!(stored_state(&store, "s1").status(), Status::Working);
    drop(store);

    let left_ended = |format: i64| {
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch(&format!(
            "UPDATE meta SET value = {format} WHERE key = 'state_format';
             UPDATE sessions SET status = 'ended',
                 state = json_set(json_remove(state, '$.marks.processes'), '$.status', 'ended');"
        ))
        .expect("leave it ended");
    };
    left_ended(STATE_FORMAT);
    let store = Store::open(&path).expect("reopen");
    assert_eq!(stored_state(&store, "s1").status(), Status::Ended);
    drop(store);

    left_ended(11);
    let store = Store::open(&path).expect("reopen");
    assert_eq!(stored_state(&store, "s1").status(), Status::Working);
    assert_eq!(stored_state(&store, "s1").facts().pid.get(), Some(&5151));
}

/// A database from before the project folder was tracked (`STATE_FORMAT` 2): its sessions have no
/// `project_dir` or `start_cwd`, and are rebuilt with them at open.
#[test]
fn sessions_from_before_the_project_folder_are_rebuilt_with_it() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let rows = session_rows_unseen(&store.conn);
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
    assert_eq!(session_rows_unseen(&store.conn), rows);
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
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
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
    append_in(&tx, &finished("e2", 2_000), Timestamp::now(), &mut NoIntake)
        .expect("append in progress");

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

// --- Links through host session ids (Claude Desktop) ---

const PARENT_HOST: &str = "local_00000000-0000-4000-8000-000000000001";
const CHILD_HOST: &str = "local_00000000-0000-4000-8000-000000000002";

/// An event of session `session` in host session `host`.
fn hosted(id: &str, session: &str, host: &str, micros: u64, body: EventBody) -> SessionEvent {
    SessionEvent {
        session: key(session),
        host_session_id: Some(host.to_owned()),
        host_title: Some(format!("Title of {session}")),
        ..event(id, micros, body)
    }
}

/// `parent`'s call that started the host session `child_host`, titled `title`.
fn starting_call(
    id: &str,
    parent: &str,
    micros: u64,
    child_host: &str,
    title: &str,
) -> SessionEvent {
    hosted(
        id,
        parent,
        PARENT_HOST,
        micros,
        EventBody::ToolFinished(nakama_schema::ToolFinished {
            tool_use_id: Some(format!("call-{id}")),
            tool_name: "mcp__ccd_session__start_session".to_owned(),
            outcome: nakama_schema::ToolOutcome::Succeeded,
            child_session: Some(nakama_schema::ChildSession {
                host_session_id: child_host.to_owned(),
                title: Some(title.to_owned()),
            }),
            ..Default::default()
        }),
    )
}

fn child_prompt(id: &str, micros: u64) -> SessionEvent {
    hosted(
        id,
        "child",
        CHILD_HOST,
        micros,
        EventBody::TurnStarted(TurnStarted::default()),
    )
}

/// The `session.started` of session `session` in the child's host session, with `source`.
fn started_in_child(id: &str, session: &str, micros: u64, source: &str) -> SessionEvent {
    hosted(
        id,
        session,
        CHILD_HOST,
        micros,
        EventBody::SessionStarted(nakama_schema::SessionStarted {
            source: Some(source.to_owned()),
            ..nakama_schema::SessionStarted::default()
        }),
    )
}

fn stored_state(store: &Store, id: &str) -> crate::reducer::SessionState {
    store.session(&key(id)).expect("read").expect("stored")
}

fn parent_of(store: &Store, id: &str) -> Option<SessionKey> {
    store
        .session(&key(id))
        .expect("read")
        .expect("stored")
        .parent()
        .cloned()
}

#[test]
fn a_child_reporting_after_the_starting_call_is_linked_by_its_first_event() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append(&starting_call(
            "e1",
            "parent",
            1_000,
            CHILD_HOST,
            "Fix login bug",
        ))
        .expect("append");
    let child = store
        .append(&child_prompt("e2", 2_000))
        .expect("append")
        .expect("new");
    assert_eq!(child.parent(), Some(&key("parent")));
    assert_eq!(
        child
            .facts()
            .host_link
            .parent
            .as_ref()
            .and_then(|link| link.title.as_deref()),
        Some("Fix login bug")
    );
    assert_eq!(parent_of(&store, "parent"), None);
}

#[test]
fn a_child_reporting_before_the_starting_call_is_linked_by_the_call() {
    let mut store = Store::open_in_memory().expect("open");
    store.append(&child_prompt("e1", 1_000)).expect("append");
    assert_eq!(parent_of(&store, "child"), None);
    let changed = store
        .append_all([&starting_call(
            "e2",
            "parent",
            2_000,
            CHILD_HOST,
            "Fix login bug",
        )])
        .expect("append");
    // The child changed without a new event of its own, and is reported with the parent.
    let keys: Vec<_> = changed
        .iter()
        .map(|state| state.key().id.as_str())
        .collect();
    assert_eq!(keys, ["parent", "child"]);
    assert_eq!(changed[1].parent(), Some(&key("parent")));
    assert_eq!(parent_of(&store, "child"), Some(key("parent")));
    // The same call again (a retried event) changes nothing.
    let again = store
        .append_all([&starting_call(
            "e2",
            "parent",
            2_000,
            CHILD_HOST,
            "Fix login bug",
        )])
        .expect("append");
    assert!(again.is_empty());
}

#[test]
fn both_arrival_orders_give_the_same_states() {
    let call = starting_call("e2", "parent", 2_000, CHILD_HOST, "Fix login bug");
    let events = [child_prompt("e1", 1_000), call, child_prompt("e3", 3_000)];
    let mut forward = Store::open_in_memory().expect("open");
    forward.append_all(&events).expect("append");
    let mut backward = Store::open_in_memory().expect("open");
    for event in events.iter().rev() {
        backward.append(event).expect("append");
    }
    for id in ["parent", "child"] {
        let a = forward.session(&key(id)).expect("read").expect("stored");
        let b = backward.session(&key(id)).expect("read").expect("stored");
        assert_eq!(a.parent(), b.parent(), "{id}");
        assert_eq!(a.facts(), b.facts(), "{id}");
    }
    assert_eq!(parent_of(&forward, "child"), Some(key("parent")));
}

#[test]
fn a_link_survives_a_restart_whichever_half_came_first() {
    for child_first in [true, false] {
        let (_dir, path) = temp_db();
        let call = starting_call("e2", "parent", 2_000, CHILD_HOST, "Fix login bug");
        let child = child_prompt("e1", 1_000);
        let (first, second) = if child_first {
            (&child, &call)
        } else {
            (&call, &child)
        };
        let mut store = Store::open(&path).expect("open");
        store.append(first).expect("append");
        drop(store);

        let mut store = Store::open(&path).expect("reopen");
        store.append(second).expect("append");
        drop(store);

        let store = Store::open(&path).expect("reopen");
        assert_eq!(
            parent_of(&store, "child"),
            Some(key("parent")),
            "child first: {child_first}"
        );
    }
}

#[test]
fn links_are_rebuilt_from_the_events() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append(&child_prompt("e1", 1_000)).expect("append");
    store
        .append(&starting_call(
            "e2",
            "parent",
            2_000,
            CHILD_HOST,
            "Fix login bug",
        ))
        .expect("append");
    let rows = session_rows_unseen(&store.conn);
    let index = index_rows(&store.conn);
    drop(store);

    // An older format, with the index lost: both are rebuilt at open.
    let conn = Connection::open(&path).expect("open");
    conn.execute_batch(
        "UPDATE meta SET value = 3 WHERE key = 'state_format';
         DELETE FROM session_hosts; DELETE FROM session_children;
         UPDATE sessions SET state = '{\"older\":true}';",
    )
    .expect("make stale");
    drop(conn);

    let mut store = Store::open(&path).expect("reopen");
    assert_eq!(session_rows_unseen(&store.conn), rows);
    assert_eq!(index_rows(&store.conn), index);
    assert_eq!(parent_of(&store, "child"), Some(key("parent")));
    // And a later session in the same host session (after `/clear`) still finds its parent.
    let cleared = started_in_child("e3", "child-2", 3_000, "clear");
    store.append(&cleared).expect("append");
    assert_eq!(parent_of(&store, "child-2"), Some(key("parent")));
}

#[test]
fn the_newest_starting_call_wins_and_a_session_is_never_its_own_parent() {
    let mut store = Store::open_in_memory().expect("open");
    store.append(&child_prompt("e1", 1_000)).expect("append");
    store
        .append(&starting_call("e3", "newer", 3_000, CHILD_HOST, "Newer"))
        .expect("append");
    store
        .append(&starting_call("e2", "older", 2_000, CHILD_HOST, "Older"))
        .expect("append");
    assert_eq!(parent_of(&store, "child"), Some(key("newer")));

    // A session whose own call names its own host session.
    let mut store = Store::open_in_memory().expect("open");
    store
        .append(&starting_call("e1", "parent", 1_000, PARENT_HOST, "Itself"))
        .expect("append");
    assert_eq!(parent_of(&store, "parent"), None);
}

#[test]
fn sessions_without_host_ids_are_not_linked() {
    let mut store = Store::open_in_memory().expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    let call = SessionEvent {
        host_session_id: Some("  ".to_owned()),
        ..starting_call("e2", "parent", 2_000, " ", "Blank")
    };
    store.append(&call).expect("append");
    assert_eq!(parent_of(&store, "s1"), None);
    assert_eq!(count(&store, "session_hosts"), 0);
    assert_eq!(count(&store, "session_children"), 0);
}

/// A `claude -p` or background job started from the child's shell inherits its host session id
/// (but not its title). It is not one of the host session's own sessions.
fn nested_start(id: &str, micros: u64) -> SessionEvent {
    SessionEvent {
        host_title: None,
        parent_session: Some(key("dispatcher")),
        ..started_in_child(id, "nested", micros, "startup")
    }
}

#[test]
fn a_nested_session_that_inherited_the_host_id_is_not_linked_in_any_order() {
    let events = [
        started_in_child("e1", "child", 1_000, "startup"),
        starting_call("e2", "parent", 500, CHILD_HOST, "Fix login bug"),
        nested_start("e3", 3_000),
        child_prompt("e4", 4_000),
    ];
    // Every arrival order: the nested session reports later, whenever it arrives.
    for order in [
        [0, 1, 2, 3],
        [2, 1, 0, 3],
        [2, 3, 0, 1],
        [1, 2, 3, 0],
        [3, 2, 1, 0],
    ] {
        let mut store = Store::open_in_memory().expect("open");
        for at in order {
            store.append(&events[at]).expect("append");
        }
        let child = stored_state(&store, "child");
        assert_eq!(child.parent(), Some(&key("parent")), "{order:?}");
        assert!(!child.facts().host_link.nested, "{order:?}");
        let nested = stored_state(&store, "nested");
        assert!(nested.facts().host_link.nested, "{order:?}");
        assert_eq!(
            nested.parent(),
            Some(&key("dispatcher")),
            "its producer's parent stands: {order:?}"
        );
        assert_eq!(nested.title(), None, "{order:?}");
        assert_eq!(
            store.replay().expect("replay"),
            store.sessions().expect("read")
        );
    }
}

#[test]
fn a_clear_or_a_resume_starts_a_successor_in_a_host_session() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append(&started_in_child("e1", "child", 1_000, "startup"))
        .expect("append");
    store
        .append(&starting_call(
            "e2",
            "parent",
            2_000,
            CHILD_HOST,
            "Fix login bug",
        ))
        .expect("append");
    // A later session seen without its start (connected mid-turn) is not taken for a successor.
    let unseen_start = SessionEvent {
        session: key("unseen"),
        ..child_prompt("e3", 3_000)
    };
    store.append(&unseen_start).expect("append");
    assert_eq!(parent_of(&store, "unseen"), None);
    assert!(stored_state(&store, "unseen").facts().host_link.nested);
    // Its `/clear` successor is.
    store
        .append(&started_in_child("e4", "cleared", 4_000, "clear"))
        .expect("append");
    assert_eq!(parent_of(&store, "cleared"), Some(key("parent")));
    // So is a session Desktop resumed in it under a new session id (after the app restarts).
    store
        .append(&started_in_child("e5", "resumed", 5_000, "resume"))
        .expect("append");
    assert_eq!(parent_of(&store, "resumed"), Some(key("parent")));
    assert_eq!(
        stored_state(&store, "resumed").title(),
        Some("Title of resumed")
    );
    // A new session started there (`startup`) is nested, and so is a compaction's.
    store
        .append(&started_in_child("e6", "fresh", 6_000, "startup"))
        .expect("append");
    store
        .append(&started_in_child("e7", "compacted", 7_000, "compact"))
        .expect("append");
    for nested in ["fresh", "compacted"] {
        assert_eq!(parent_of(&store, nested), None, "{nested}");
        assert!(
            stored_state(&store, nested).facts().host_link.nested,
            "{nested}"
        );
    }
}

#[test]
fn a_late_earlier_event_moves_ownership_of_the_host_session() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append(&starting_call(
            "e1",
            "parent",
            500,
            CHILD_HOST,
            "Fix login bug",
        ))
        .expect("append");
    // The nested session arrives first; the child's first event, older, arrives after it.
    store.append(&nested_start("e2", 3_000)).expect("append");
    assert_eq!(
        parent_of(&store, "nested"),
        Some(key("parent")),
        "for now, the first seen"
    );
    let changed = store
        .append_all([&child_prompt("e3", 1_000)])
        .expect("append");
    let keys: Vec<_> = changed
        .iter()
        .map(|state| state.key().id.as_str())
        .collect();
    assert_eq!(
        keys,
        ["child", "nested"],
        "the nested session is sent again"
    );
    assert_eq!(parent_of(&store, "child"), Some(key("parent")));
    assert_eq!(parent_of(&store, "nested"), Some(key("dispatcher")));
}

#[test]
fn a_session_resumed_in_another_host_session_leaves_the_old_one() {
    let other_host = "local_00000000-0000-4000-8000-000000000009";
    let mut store = Store::open_in_memory().expect("open");
    store
        .append(&starting_call(
            "e1",
            "parent",
            500,
            CHILD_HOST,
            "Fix login bug",
        ))
        .expect("append");
    store
        .append(&started_in_child("e2", "child", 1_000, "startup"))
        .expect("append");
    assert_eq!(parent_of(&store, "child"), Some(key("parent")));
    let resumed = SessionEvent {
        host_session_id: Some(other_host.to_owned()),
        ..started_in_child("e3", "child", 2_000, "resume")
    };
    store.append(&resumed).expect("append");
    assert_eq!(
        parent_of(&store, "child"),
        None,
        "nobody started the new host session"
    );
    assert_eq!(
        store.replay().expect("replay"),
        store.sessions().expect("read")
    );
}

#[test]
fn a_nested_session_is_never_promoted_when_the_owner_leaves() {
    let other_host = "local_00000000-0000-4000-8000-000000000009";
    let leaves = SessionEvent {
        host_session_id: Some(other_host.to_owned()),
        ..started_in_child("e4", "child", 4_000, "resume")
    };
    let events = [
        starting_call("e1", "parent", 500, CHILD_HOST, "Fix login bug"),
        started_in_child("e2", "child", 1_000, "startup"),
        nested_start("e3", 3_000),
        leaves,
    ];
    let mut results = Vec::new();
    for order in [
        [0, 1, 2, 3],
        [3, 2, 1, 0],
        [2, 3, 0, 1],
        [1, 3, 2, 0],
        [0, 2, 3, 1],
    ] {
        let mut store = Store::open_in_memory().expect("open");
        for at in order {
            store.append(&events[at]).expect("append");
        }
        let nested = stored_state(&store, "nested");
        assert!(nested.facts().host_link.nested, "{order:?}");
        assert_eq!(nested.parent(), Some(&key("dispatcher")), "{order:?}");
        assert_eq!(parent_of(&store, "child"), None, "{order:?}");
        assert_eq!(
            store.replay().expect("replay"),
            store.sessions().expect("read")
        );
        results.push(link_facts(&store, &["parent", "child", "nested"]));
    }
    assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
}

/// The facts of `ids` that links decide, which must not depend on arrival order.
fn link_facts(
    store: &Store,
    ids: &[&str],
) -> Vec<(String, crate::reducer::HostLink, Option<String>)> {
    ids.iter()
        .map(|id| {
            let state = stored_state(store, id);
            (
                (*id).to_owned(),
                state.facts().host_link.clone(),
                state.title().map(str::to_owned),
            )
        })
        .collect()
}

/// Every order of `items`.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(at);
        for mut tail in permutations(&rest) {
            tail.insert(0, item.clone());
            all.push(tail);
        }
    }
    all
}

#[test]
fn links_do_not_depend_on_arrival_order() {
    let other_host = "local_00000000-0000-4000-8000-000000000009";
    let events = vec![
        starting_call("e1", "parent", 500, CHILD_HOST, "Fix login bug"),
        started_in_child("e2", "child", 1_000, "startup"),
        nested_start("e3", 3_000),
        started_in_child("e4", "cleared", 4_000, "clear"),
        SessionEvent {
            host_session_id: Some(other_host.to_owned()),
            ..started_in_child("e5", "child", 5_000, "resume")
        },
        starting_call("e6", "parent", 6_000, CHILD_HOST, "Fix login bug again"),
    ];
    let ids = ["parent", "child", "nested", "cleared"];
    let mut expected = None;
    for order in permutations(&events) {
        let mut store = Store::open_in_memory().expect("open");
        store.append_all(&order).expect("append");
        let facts = link_facts(&store, &ids);
        match &expected {
            None => expected = Some(facts),
            Some(expected) => assert_eq!(&facts, expected),
        }
    }
    let expected = expected.expect("at least one order");
    // `cleared` is linked with the newest call's title; `child` left; `nested` stays nested.
    assert_eq!(
        expected[3]
            .1
            .parent
            .as_ref()
            .map(|link| (link.key.id.as_str(), link.title.as_deref())),
        Some(("parent", Some("Fix login bug again")))
    );
    assert!(expected[1].1.parent.is_none());
    assert!(expected[2].1.nested);
}

/// A main-agent permission tied to its call by digest, a reminder, and a background sub-agent's
/// permission that outlives the main turn (HKH-3), in the order the hooks fire.
fn waits_day() -> Vec<SessionEvent> {
    use nakama_schema::{
        AttentionRequest, AttentionRequested, SessionUpdated, ToolFinished, ToolStarted,
    };
    let started = |id: &str, micros, call: &str, agent: Option<&str>| {
        event(
            id,
            micros,
            EventBody::ToolStarted(ToolStarted {
                tool_use_id: Some(call.to_owned()),
                tool_name: "Bash".to_owned(),
                prompt_id: Some("p1".to_owned()),
                agent_id: agent.map(str::to_owned),
                input_digest: Some(format!("digest-{call}")),
                ..ToolStarted::default()
            }),
        )
    };
    let asked = |id: &str, micros, call: &str, agent: Option<&str>| {
        event(
            id,
            micros,
            EventBody::AttentionRequested(AttentionRequested {
                prompt_id: Some("p1".to_owned()),
                agent_id: agent.map(str::to_owned),
                input_digest: Some(format!("digest-{call}")),
                ..AttentionRequested::new(AttentionRequest::Permission {
                    tool_name: Some("Bash".to_owned()),
                    summary: Some("touch file".to_owned()),
                    message: None,
                })
            }),
        )
    };
    let done = |id: &str, micros, call: &str| {
        event(
            id,
            micros,
            EventBody::ToolFinished(ToolFinished {
                tool_use_id: Some(call.to_owned()),
                tool_name: "Bash".to_owned(),
                ..ToolFinished::default()
            }),
        )
    };
    let reminder = event(
        "e5",
        6_040,
        EventBody::AttentionRequested(AttentionRequested {
            prompt_id: Some("p1".to_owned()),
            reminder: true,
            ..AttentionRequested::new(AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: Some("Claude needs your permission".to_owned()),
            })
        }),
    );
    vec![
        prompt("e1", 10),
        started("e2", 30, "main", None),
        asked("e3", 40, "main", None),
        reminder,
        done("e6", 7_000, "main"),
        finished("e7", 8_000),
        started("e8", 9_000, "sub", Some("agent-1")),
        asked("e9", 9_100, "sub", Some("agent-1")),
        prompt("e10", 10_000),
        finished("e11", 11_000),
        event(
            "e12",
            12_000,
            EventBody::SessionUpdated(SessionUpdated {
                title: Some("Waits".to_owned()),
                ..SessionUpdated::default()
            }),
        ),
    ]
}

#[test]
fn waits_rebuild_to_the_stored_state_in_any_arrival_order() {
    let events = waits_day();
    let mut first_state = None;
    for order in 0..24 {
        // A different arrival order each time: rotate, then reverse every other one.
        let mut arrival = events.clone();
        let len = arrival.len();
        arrival.rotate_left(order % len);
        if order % 2 == 1 {
            arrival.reverse();
        }
        let mut store = Store::open_in_memory().expect("open");
        for event in &arrival {
            store.append(event).expect("append");
        }
        let state = stored_state(&store, "s1");
        assert_eq!(state.status(), crate::reducer::Status::NeedsYou, "{order}");
        let attention = state.attention().expect("needs you");
        assert_eq!(attention.tool_use_id.as_deref(), Some("sub"));
        assert_eq!(attention.agent_id.as_deref(), Some("agent-1"));
        assert_eq!(attention.since(), Timestamp::from_micros(9_100));

        // A rebuild replays the stored events in their stored order.
        let rebuilt = store.replay().expect("replay");
        assert_eq!(rebuilt, vec![state.clone()], "{order}: rebuild");
        // `status_since` follows the arrival order; nothing else does.
        let mut stored = serde_json::to_value(&state).expect("serializes");
        stored["status_since"] = serde_json::Value::Null;
        match &first_state {
            None => first_state = Some(stored),
            Some(first) => assert_eq!(&stored, first, "{order}: arrival order"),
        }
    }
}

// --- When the user saw a session (ING-8, PRD 03 FR-18b) ---

fn finished_without_message(id: &str, micros: u64) -> SessionEvent {
    event(id, micros, EventBody::TurnFinished(TurnFinished::default()))
}

fn us(micros: u64) -> Timestamp {
    Timestamp::from_micros(micros)
}

#[test]
fn a_finished_turn_is_unread_until_the_session_is_seen() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append_all(&[prompt("e1", 1_000), finished("e2", 2_000)])
        .expect("append");
    let state = stored_state(&store, "s1");
    assert!(state.unread());
    assert_eq!(state.last_message_at(), Some(us(2_000)));

    // Seen before the message: still unread, so nothing to report, but recorded.
    assert_eq!(store.mark_seen(&key("s1"), us(1_500)).expect("mark"), None);
    assert_eq!(stored_state(&store, "s1").seen_at(), Some(us(1_500)));
    let seen = store.mark_seen(&key("s1"), us(2_500)).expect("mark");
    let seen = seen.expect("changed");
    assert!(!seen.unread());
    assert_eq!(seen.seen_at(), Some(us(2_500)));
    assert_eq!(stored_state(&store, "s1"), seen);

    // Nothing to report: seen as late already, read already (only the time moves, and is saved),
    // or no such session.
    assert_eq!(store.mark_seen(&key("s1"), us(2_500)).expect("mark"), None);
    assert_eq!(store.mark_seen(&key("s1"), us(2_600)).expect("mark"), None);
    assert_eq!(stored_state(&store, "s1").seen_at(), Some(us(2_600)));
    assert_eq!(store.mark_seen(&key("s1"), us(2_000)).expect("mark"), None);
    assert_eq!(
        store.mark_seen(&key("nope"), us(3_000)).expect("mark"),
        None
    );
    assert!(store.session(&key("nope")).expect("read").is_none());

    // Later events keep it; a new message after it is unread again.
    store
        .append_all(&[prompt("e3", 3_000), finished_without_message("e4", 4_000)])
        .expect("append");
    let answered = stored_state(&store, "s1");
    assert_eq!(answered.seen_at(), Some(us(2_600)));
    assert!(!answered.unread());
    store.append(&finished("e5", 5_000)).expect("append");
    assert!(stored_state(&store, "s1").unread());
}

#[test]
fn seeing_an_ended_session_keeps_when_its_end_was_stored() {
    let mut store = Store::open_in_memory().expect("open");
    store.set_clock(std::sync::Arc::new(|| Timestamp::from_micros(10_000)));
    store
        .append_all(&[
            prompt("e1", 1_000),
            finished("e2", 2_000),
            event(
                "e3",
                3_000,
                EventBody::SessionEnded(nakama_schema::SessionEnded::default()),
            ),
        ])
        .expect("append");
    let ended_seen = |store: &Store| -> Option<i64> {
        store
            .conn
            .query_row(
                "SELECT ended_seen_us FROM sessions WHERE session_id = 's1'",
                [],
                |row| row.get(0),
            )
            .expect("row")
    };
    assert_eq!(ended_seen(&store), Some(10_000));
    store.set_clock(std::sync::Arc::new(|| Timestamp::from_micros(90_000)));
    // Ended is never Unread, so nothing to report; the time is saved.
    assert_eq!(store.mark_seen(&key("s1"), us(80_000)).expect("mark"), None);
    let state = stored_state(&store, "s1");
    assert_eq!(state.status(), Status::Ended);
    assert_eq!(state.seen_at(), Some(us(80_000)));
    assert_eq!(
        ended_seen(&store),
        Some(10_000),
        "retention still counts from the end"
    );
}

#[test]
fn a_rebuild_keeps_when_each_session_was_seen() {
    let mut store = Store::open_in_memory().expect("open");
    store.append_all(&fixture_day()).expect("append_all");
    let sessions = store.sessions().expect("sessions");
    for (n, state) in sessions.iter().enumerate() {
        let at = state.last_event_at().as_micros() + u64::try_from(n).expect("small");
        store.mark_seen(state.key(), us(at)).expect("mark");
    }
    let before = store.sessions().expect("sessions");
    assert!(before.iter().all(|state| state.seen_at().is_some()));

    assert_eq!(store.replay().expect("replay"), before);
    store.rebuild().expect("rebuild");
    assert_eq!(store.sessions().expect("sessions"), before);
}

#[test]
fn a_trimmed_session_keeps_its_message_and_when_it_was_seen() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append_all(&[prompt("e1", 1_000), finished("e2", 2_000)])
        .expect("append");
    store.mark_seen(&key("s1"), us(1_500)).expect("mark");
    // Retention deletes both events: the session starts from its stored facts.
    assert_eq!(store.delete_events_before(us(3_000), 10).expect("trim"), 2);
    store.rebuild().expect("rebuild");
    let state = stored_state(&store, "s1");
    assert_eq!(state.seen_at(), Some(us(1_500)));
    assert_eq!(state.last_message_at(), Some(us(2_000)));
    assert!(state.unread());
}

fn task_notification(id: &str, micros: u64) -> SessionEvent {
    event(
        id,
        micros,
        EventBody::TurnStarted(TurnStarted {
            task_notification: true,
            ..TurnStarted::default()
        }),
    )
}

/// A later turn ended without a message, so the stored preview is the older turn's: a rebuild
/// from the trimmed session's facts must not date the message at that later turn end.
#[test]
fn a_trimmed_session_does_not_date_its_message_at_a_later_turn_end() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append_all(&[
            prompt("e1", 1_000),
            finished("e2", 2_000),
            task_notification("e3", 3_000),
            finished_without_message("e4", 4_000),
        ])
        .expect("append");
    store.mark_seen(&key("s1"), us(2_500)).expect("mark");
    let before = stored_state(&store, "s1");
    assert!(!before.unread());
    assert_eq!(store.delete_events_before(us(3_500), 10).expect("trim"), 3);
    store.rebuild().expect("rebuild");
    let state = stored_state(&store, "s1");
    assert_eq!(state.last_message_at(), Some(us(2_000)));
    assert!(!state.unread());
}

/// The newest event is not a turn end at all: a rebuild must still find the message.
#[test]
fn a_trimmed_session_keeps_a_message_older_than_its_newest_event() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .append_all(&[
            prompt("e1", 1_000),
            finished("e2", 2_000),
            task_notification("e3", 3_000),
            event(
                "e4",
                4_000,
                EventBody::TurnFailed(nakama_schema::TurnFailed::default()),
            ),
        ])
        .expect("append");
    assert!(stored_state(&store, "s1").unread());
    assert_eq!(store.delete_events_before(us(3_500), 10).expect("trim"), 3);
    store.rebuild().expect("rebuild");
    let state = stored_state(&store, "s1");
    assert_eq!(state.last_message_at(), Some(us(2_000)));
    assert!(state.unread());
}

fn failed(id: &str, micros: u64) -> SessionEvent {
    event(
        id,
        micros,
        EventBody::TurnFailed(nakama_schema::TurnFailed::default()),
    )
}

/// The user's prompt after the message answered it; the prompt is trimmed, the message read stays
/// read after a rebuild, whichever way the prompt's turn ended.
#[test]
fn a_trimmed_prompt_still_answers_the_message_before_it() {
    for (name, end) in [
        ("failed", failed("e4", 4_000)),
        ("no message", finished_without_message("e4", 4_000)),
    ] {
        let mut store = Store::open_in_memory().expect("open");
        store
            .append_all(&[
                prompt("e1", 1_000),
                finished("e2", 2_000),
                prompt("e3", 3_000),
                end,
            ])
            .expect("append");
        let before = stored_state(&store, "s1");
        assert_eq!(before.status(), Status::Idle, "{name}");
        assert!(!before.unread(), "{name}");
        assert_eq!(store.delete_events_before(us(4_500), 10).expect("trim"), 4);
        store.rebuild().expect("rebuild");
        let state = stored_state(&store, "s1");
        assert_eq!(state.last_message_at(), Some(us(2_000)), "{name}");
        assert!(
            !state.unread(),
            "{name}: still answered by the trimmed prompt"
        );
    }
}

/// Random timelines delivered in random order, then trimmed at a random point and rebuilt: the
/// rebuilt session reports the same last message, and the same Unread whenever trimming left its
/// status as it was (a session active within the event window keeps its latest turn, Q32).
#[test]
fn trimming_and_rebuilding_keeps_unread() {
    let mut rng = 0x2545_F491_4F6C_DD1D_u64;
    let mut below = |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let mut compared = 0;
    for case in 0..400 {
        let mut events = Vec::new();
        let mut now = 0;
        for step in 0..3 + below(10) {
            now += 1_000 * (1 + below(3));
            let id = format!("c{case}-{step}");
            events.push(match below(8) {
                0 => prompt(&id, now),
                1 => task_notification(&id, now),
                2 | 3 => finished(&id, now),
                4 => finished_without_message(&id, now),
                5 => failed(&id, now),
                6 => event(
                    &id,
                    now,
                    EventBody::SessionEnded(nakama_schema::SessionEnded::default()),
                ),
                _ => event(
                    &id,
                    now,
                    EventBody::SessionStarted(nakama_schema::SessionStarted::default()),
                ),
            });
        }
        for i in (1..events.len()).rev() {
            events.swap(i, usize::try_from(below(i as u64 + 1)).expect("small"));
        }
        let mut store = Store::open_in_memory().expect("open");
        store.append_all(&events).expect("append");
        if below(2) == 0 {
            store
                .mark_seen(&key("s1"), us(below(now + 1_000)))
                .expect("mark");
        }
        let live = stored_state(&store, "s1");
        store
            .delete_events_before(us(below(now + 2_000)), 1_000)
            .expect("trim");
        store.rebuild().expect("rebuild");
        let rebuilt = stored_state(&store, "s1");
        assert_eq!(
            rebuilt.last_message_at(),
            live.last_message_at(),
            "case {case}: {events:#?}"
        );
        if rebuilt.status() == live.status() {
            compared += 1;
            assert_eq!(rebuilt.unread(), live.unread(), "case {case}: {events:#?}");
        }
    }
    assert!(compared > 300, "only {compared} cases kept their status");
}

/// A database written before Nakama recorded when the user saw a session: every session counts as
/// seen when it is rebuilt at open, so none turns Unread at once; a later message does.
#[test]
fn sessions_from_before_unread_count_as_seen_at_upgrade() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store
        .append_all(&[prompt("e1", 1_000), finished("e2", 2_000)])
        .expect("append");
    assert!(stored_state(&store, "s1").unread());
    drop(store);

    let conn = Connection::open(&path).expect("open");
    conn.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'state_format'",
        [seen::SEEN_SINCE_FORMAT - 1],
    )
    .expect("older format");
    drop(conn);

    let mut store = Store::open(&path).expect("reopen");
    assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
    let state = stored_state(&store, "s1");
    assert!(!state.unread());
    assert_eq!(state.last_message_at(), Some(us(2_000)));
    let seen_at = state.seen_at().expect("seen at upgrade");
    store
        .append_all(&[
            prompt("e3", seen_at.as_micros() + 1),
            finished("e4", seen_at.as_micros() + 2),
        ])
        .expect("append");
    assert!(stored_state(&store, "s1").unread());

    // A rebuild from the current format keeps what was seen and adds nothing.
    let before = store.sessions().expect("sessions");
    let conn = Connection::open(&path).expect("open");
    conn.execute("DELETE FROM meta WHERE key = 'state_format'", [])
        .expect("forget format");
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('state_format', ?1)",
        [STATE_FORMAT],
    )
    .expect("current format");
    drop(conn);
    store.rebuild().expect("rebuild");
    assert_eq!(store.sessions().expect("sessions"), before);
}

/// Databases written by the formats just before unread state (9 and 10: sub-agents and answered
/// prompts) have sessions with no seen time and no message marks. Opened by this build, they are
/// rebuilt, and every session counts as seen at open: a finished turn from before the upgrade is
/// not Unread, a trimmed one included, while a message after it is.
#[test]
fn a_format_10_database_counts_every_session_as_seen() {
    const _: () = assert!(seen::SEEN_SINCE_FORMAT == 11 && STATE_FORMAT == 12);
    for format in [9, 10] {
        let (_dir, path) = temp_db();
        let mut store = Store::open(&path).expect("open");
        store
            .append_all(&[prompt("e1", 1_000), finished("e2", 2_000)])
            .expect("append");
        let mut trimmed = finished("t2", 2_000);
        trimmed.session = key("trimmed");
        let mut asked = prompt("t1", 1_000);
        asked.session = key("trimmed");
        store.append_all(&[asked, trimmed]).expect("append");
        drop(store);

        // As that format wrote them: no unread state at all, and the trimmed session's events gone.
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch(&format!(
            "UPDATE meta SET value = {format} WHERE key = 'state_format';
             UPDATE sessions SET state = json_remove(state, '$.seen', '$.marks.message',
                                                     '$.marks.answered');
             DELETE FROM events WHERE session_id = 'trimmed';
             UPDATE sessions SET events_trimmed = 1 WHERE session_id = 'trimmed';"
        ))
        .expect("older format");
        drop(conn);

        let mut store = Store::open(&path).expect("reopen");
        assert_eq!(stored_state_format(&store.conn), Some(STATE_FORMAT));
        assert!(all_seen(&store), "format {format}");
        let state = stored_state(&store, "s1");
        assert_eq!(state.last_message_at(), Some(us(2_000)), "format {format}");
        let seen_at = state.seen_at().expect("seen at upgrade");
        assert!(seen_at > us(2_000), "format {format}");
        // The trimmed session's message time is gone with its events; it is not Unread.
        let trimmed = stored_state(&store, "trimmed");
        assert_eq!(trimmed.last_message_at(), None, "format {format}");
        assert!(!trimmed.unread(), "format {format}");

        // A message after the upgrade is Unread.
        store
            .append(&finished("e3", seen_at.as_micros() + 1))
            .expect("append");
        assert!(stored_state(&store, "s1").unread(), "format {format}");
    }
}

// --- Pinned projects (PRD 07 FR-5b) ---

fn pinned_names(pins: &[super::PinnedProject]) -> Vec<&str> {
    pins.iter().map(|pin| pin.project.as_str()).collect()
}

#[test]
fn projects_are_pinned_in_order_and_unpinned() {
    let mut store = Store::open_in_memory().expect("open");
    store.set_clock(std::sync::Arc::new(|| Timestamp::from_micros(5_000)));
    assert!(store.pinned_projects().expect("pins").is_empty());

    store.pin_project("/repos/beta").expect("pin");
    let pins = store.pin_project("/repos/alpha").expect("pin");
    assert_eq!(pinned_names(&pins), ["/repos/beta", "/repos/alpha"]);
    assert_eq!(pins[0].pinned_at, Timestamp::from_micros(5_000));

    // Pinning again keeps its place, with trailing slashes too.
    store.pin_project("/repos/beta").expect("pin again");
    let pins = store.pin_project("/repos/beta//").expect("pin as written");
    assert_eq!(pinned_names(&pins), ["/repos/beta", "/repos/alpha"]);

    // Unpinned and pinned again, it goes last.
    let pins = store.unpin_project("/repos/beta").expect("unpin");
    assert_eq!(pinned_names(&pins), ["/repos/alpha"]);
    let pins = store.pin_project("/repos/beta").expect("pin");
    assert_eq!(pinned_names(&pins), ["/repos/alpha", "/repos/beta"]);
    // Unpinning a project that is not pinned changes nothing.
    let pins = store.unpin_project("/repos/gamma").expect("unpin other");
    assert_eq!(pinned_names(&pins), ["/repos/alpha", "/repos/beta"]);
}

#[test]
fn pins_survive_a_reopen_and_a_rebuild() {
    let (_dir, path) = temp_db();
    let mut store = Store::open(&path).expect("open");
    store.append(&prompt("e1", 1_000)).expect("append");
    store.pin_project("/repos/alpha").expect("pin");
    store.pin_project("/repos/beta").expect("pin");
    drop(store);

    let mut store = Store::open(&path).expect("reopen");
    assert_eq!(
        pinned_names(&store.pinned_projects().expect("pins")),
        ["/repos/alpha", "/repos/beta"]
    );
    store.rebuild().expect("rebuild");
    assert_eq!(
        pinned_names(&store.pinned_projects().expect("pins")),
        ["/repos/alpha", "/repos/beta"]
    );
}

#[test]
fn project_keys_are_absolute_folders_as_written() {
    use super::pins::{MAX_PROJECT_BYTES, project_key};

    assert_eq!(project_key("/repos/app").as_deref(), Some("/repos/app"));
    assert_eq!(project_key("/repos/app///").as_deref(), Some("/repos/app"));
    assert_eq!(project_key("/").as_deref(), Some("/"));
    assert_eq!(project_key("//").as_deref(), Some("/"));
    // A folder's name may start or end with a space: kept, as Home keeps it in a card's id.
    assert_eq!(project_key("/repos/app ").as_deref(), Some("/repos/app "));
    assert_eq!(project_key("/repos/ app/").as_deref(), Some("/repos/ app"));
    assert_eq!(project_key("/repos/app /").as_deref(), Some("/repos/app "));
    for invalid in [
        "",
        "   ",
        " /repos/app",
        "repos/app",
        "./app",
        "~/app",
        "/repos/a\0pp",
    ] {
        assert_eq!(project_key(invalid), None, "{invalid:?}");
    }
    let longest = format!("/{}", "a".repeat(MAX_PROJECT_BYTES - 1));
    assert_eq!(project_key(&longest).as_deref(), Some(longest.as_str()));
    assert_eq!(project_key(&format!("{longest}b")), None);
}

#[test]
fn an_invalid_project_is_refused_and_changes_nothing() {
    let mut store = Store::open_in_memory().expect("open");
    store.pin_project("/repos/alpha").expect("pin");
    for invalid in ["", "  ", " /repos/alpha", "relative/path", "/a\0b"] {
        assert!(
            matches!(store.pin_project(invalid), Err(StoreError::InvalidProject(given)) if given == invalid),
            "pin {invalid:?}"
        );
        assert!(
            matches!(
                store.unpin_project(invalid),
                Err(StoreError::InvalidProject(_))
            ),
            "unpin {invalid:?}"
        );
    }
    assert_eq!(
        pinned_names(&store.pinned_projects().expect("pins")),
        ["/repos/alpha"]
    );
    // Unpinning takes the key as written too.
    let pins = store.unpin_project("/repos/alpha/").expect("unpin");
    assert!(pins.is_empty());
}

#[test]
fn a_folder_with_spaces_at_its_ends_is_pinned_apart_from_its_trimmed_twin() {
    let mut store = Store::open_in_memory().expect("open");
    store
        .pin_project("/repos/app ")
        .expect("pin trailing space");
    let pins = store.pin_project("/repos/ app").expect("pin leading space");
    assert_eq!(pinned_names(&pins), ["/repos/app ", "/repos/ app"]);
    // Neither is the folder without the space.
    let pins = store.unpin_project("/repos/app").expect("unpin other");
    assert_eq!(pinned_names(&pins), ["/repos/app ", "/repos/ app"]);
    let pins = store.unpin_project("/repos/app /").expect("unpin");
    assert_eq!(pinned_names(&pins), ["/repos/ app"]);
}
