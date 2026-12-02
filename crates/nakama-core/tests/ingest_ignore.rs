//! The ingest server with the app's intake (PRD 03 FR-17, FR-18, AC-9): an ignored session's
//! events are never stored nor reported as changed, a change to the list applies to the next
//! batch, with no restart, and Nakama's own ends of hidden sessions are never dropped.

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use nakama_core::ignore::{Ignore, IgnoreList, Matcher};
use nakama_core::ingest::{IngestServer, LiveIntake};
use nakama_core::reducer::Status;
use nakama_core::retention::{self, IGNORED_REASON, RetentionConfig};
use nakama_core::store::{Intake, Store};
use nakama_schema::framing::encode_batch;
use nakama_schema::{Batch, EventBody, Message, SessionEnded, SessionEvent, Timestamp};
use tempfile::TempDir;

use common::{config, event, key, start_server, stored_ids};

/// How long a test waits for a batch it sent to be committed. Only a broken server takes this
/// long; it turns a hang into a failure.
const COMMIT_LIMIT: Duration = Duration::from_secs(10);

fn in_folder(session: &str, id: &str, folder: &str) -> SessionEvent {
    let mut event = event(session, id, Timestamp::now().as_micros());
    event.project_dir = Some(folder.to_owned());
    event.cwd = Some(folder.to_owned());
    // This test's own process: its launcher is resolved from the live process table.
    event.pid = Some(std::process::id());
    event
}

fn batch(events: Vec<SessionEvent>) -> Vec<u8> {
    encode_batch(&Batch::new(events.into_iter().map(Message::from).collect())).expect("encode")
}

fn folders(folders: &[&str]) -> IgnoreList {
    IgnoreList {
        folders: folders.iter().map(|&folder| folder.to_owned()).collect(),
        launchers: Vec::new(),
    }
}

#[test]
fn ignored_sessions_are_never_stored_and_the_list_applies_live() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let ignore = Arc::new(Ignore::in_memory(None));
    ignore.set(&folders(&["/ignored/"])).unwrap();
    let server = IngestServer::bind(&config)
        .unwrap()
        .with_intake(LiveIntake::new(Arc::clone(&ignore)));
    let (committed, commits) = mpsc::channel::<Vec<String>>();
    let server = start_server(server, &config, move |changed| {
        let ids = changed.iter().map(|state| state.key().id.clone()).collect();
        let _ = committed.send(ids);
    });

    // One connection, so its batches are committed in order.
    let mut producer = UnixStream::connect(&server.socket).unwrap();
    producer
        .write_all(&batch(vec![
            in_folder("hidden", "e1", "/ignored/task-1"),
            in_folder("shown", "e2", "/work/project"),
        ]))
        .unwrap();
    assert_eq!(commits.recv_timeout(COMMIT_LIMIT).unwrap(), ["shown"]);

    // Now the other way round: the next batch already follows the new list.
    ignore.set(&folders(&["/work"])).unwrap();
    producer
        .write_all(&batch(vec![
            in_folder("shown", "e3", "/work/project"),
            in_folder("hidden", "e4", "/ignored/task-1"),
        ]))
        .unwrap();
    assert_eq!(commits.recv_timeout(COMMIT_LIMIT).unwrap(), ["hidden"]);
    drop(producer);

    let database = server.database.clone();
    let (_, changes) = server.stop();
    assert_eq!(stored_ids(&database, "shown"), ["e2"]);
    assert_eq!(stored_ids(&database, "hidden"), ["e4"]);
    let reported: Vec<_> = changes
        .iter()
        .map(|state| state.key().id.as_str())
        .collect();
    assert_eq!(reported, ["shown", "hidden"]);
    // The launch was looked up for the reporting process.
    assert_eq!(
        changes[0].launch().map(|launch| launch.pid),
        Some(std::process::id())
    );
}

const DAY_US: u64 = 24 * 60 * 60 * 1_000_000;

/// Stops `server`, failing the test instead of hanging if it does not stop within `limit` (a
/// retention thread that misses its wake-up would hold the store thread open).
fn stop_within(server: common::Running, limit: Duration) {
    let (stopped, done) = mpsc::channel();
    std::thread::spawn(move || {
        server.stop();
        let _ = stopped.send(());
    });
    done.recv_timeout(limit)
        .expect("the server did not stop in time");
}

/// An event of `session` in `folder` at `micros`, from process `pid`.
fn at(session: &str, id: &str, micros: u64, folder: &str, pid: Option<u32>) -> SessionEvent {
    let mut event = event(session, id, micros);
    event.project_dir = Some(folder.to_owned());
    event.cwd = Some(folder.to_owned());
    event.pid = pid;
    event
}

fn ended_at(session: &str, id: &str, micros: u64, folder: &str) -> SessionEvent {
    SessionEvent {
        body: EventBody::SessionEnded(SessionEnded { reason: None }),
        ..at(session, id, micros, folder, Some(1))
    }
}

fn status_of(database: &std::path::Path, session: &str) -> Option<(Status, Option<String>)> {
    let state = Store::open(database)
        .unwrap()
        .session(&key(session))
        .unwrap()?;
    Some((state.status(), state.facts().end_reason.get().cloned()))
}

/// Ignoring `/ignored` (and later `/later`) with retention on: Nakama's own synthetic ends are
/// never dropped, so a hidden session still ends, is deleted in time, and an entry added while
/// the app runs ends the open sessions it hides at once.
#[test]
fn hidden_sessions_still_end_and_are_deleted() {
    let dir = TempDir::new().unwrap();
    let config = {
        let mut config = config(dir.path());
        config.retention = Some(RetentionConfig {
            pause: Duration::ZERO,
            ..RetentionConfig::default()
        });
        config
    };
    let now = Timestamp::now().as_micros();
    {
        let mut store = Store::open(&config.database_path).unwrap();
        store
            .append_all(&[
                // Working when it was hidden, quiet since, with a process to watch.
                at("hidden", "h1", now - 2 * DAY_US, "/ignored/a", Some(7)),
                // Still working when its folder is added later.
                at("later", "l1", now - 60_000_000, "/later/b", Some(8)),
                at("shown", "s1", now - 60_000_000, "/work", Some(9)),
            ])
            .unwrap();
    }
    let ignore = Arc::new(Ignore::in_memory(None));
    ignore.set(&folders(&["/ignored"])).unwrap();
    let clock = Arc::new(AtomicU64::new(now));
    let mut server = IngestServer::bind(&config)
        .unwrap()
        .with_ignore(Arc::clone(&ignore));
    let reading = Arc::clone(&clock);
    server.set_clock(Arc::new(move || {
        Timestamp::from_micros(reading.load(Ordering::SeqCst))
    }));
    let (removed_tx, removed) = mpsc::channel();
    server.on_removed(move |keys| {
        let _ = removed_tx.send(keys);
    });
    let (ended_tx, ended) = mpsc::channel::<String>();
    let server = start_server(server, &config, move |changed| {
        for state in changed {
            if state.status() == Status::Ended {
                let _ = ended_tx.send(state.key().id.clone());
            }
        }
    });

    // The startup pass ends the hidden session: its synthetic end is stored, not dropped.
    assert_eq!(ended.recv_timeout(COMMIT_LIMIT).unwrap(), "hidden");
    assert_eq!(
        status_of(&server.database, "hidden"),
        Some((Status::Ended, Some(IGNORED_REASON.to_owned())))
    );

    // An entry added while the app runs wakes retention, which ends what it hides at once.
    ignore.set(&folders(&["/ignored", "/later"])).unwrap();
    assert_eq!(ended.recv_timeout(COMMIT_LIMIT).unwrap(), "later");
    assert_eq!(
        status_of(&server.database, "later"),
        Some((Status::Ended, Some(IGNORED_REASON.to_owned())))
    );
    assert_eq!(
        status_of(&server.database, "shown").unwrap().0,
        Status::Working
    );

    // A week later both are deleted, like any ended session.
    clock.store(now + 8 * DAY_US, Ordering::SeqCst);
    ignore.set(&folders(&["/ignored", "/later"])).unwrap();
    let mut deleted: Vec<String> = Vec::new();
    while deleted.len() < 2 {
        deleted.extend(
            removed
                .recv_timeout(COMMIT_LIMIT)
                .unwrap()
                .into_iter()
                .map(|key| key.id),
        );
    }
    deleted.sort();
    assert_eq!(deleted, ["hidden", "later"]);
    let database = server.database.clone();
    stop_within(server, COMMIT_LIMIT);
    assert_eq!(status_of(&database, "hidden"), None);
    assert_eq!(status_of(&database, "shown").unwrap().0, Status::Working);
}

/// An intake that only ignores `/ignored`, as the store sees it.
#[derive(Debug)]
struct IgnoringFolder;

impl Intake for IgnoringFolder {
    fn ignores_folders(&self, folders: &[&str]) -> bool {
        folders.iter().any(|folder| folder.starts_with("/ignored"))
    }
}

#[test]
fn ending_ignored_sessions_is_soft_and_leaves_the_rest() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nakama.db");
    let mut writer = Store::open(&path).unwrap();
    writer
        .append_all(&[
            at("open", "o1", 1_000, "/ignored/a", Some(7)),
            at("done", "d1", 1_000, "/ignored/b", Some(8)),
            ended_at("done", "d2", 2_000, "/ignored/b"),
            at("shown", "s1", 1_000, "/work", Some(9)),
        ])
        .unwrap();
    let reader = Store::open(&path).unwrap();
    let matcher = Matcher::with(&folders(&["/ignored"]), None, false, |_| None).unwrap();
    let now = Timestamp::from_micros(5_000);

    assert_eq!(
        retention::end_ignored(&reader, &mut writer, &Matcher::default(), now, 10).unwrap(),
        0
    );
    assert_eq!(
        retention::end_ignored(&reader, &mut writer, &matcher, now, 10).unwrap(),
        1
    );
    assert_eq!(
        status_of(&path, "open"),
        Some((Status::Ended, Some(IGNORED_REASON.to_owned())))
    );
    assert_eq!(status_of(&path, "done"), Some((Status::Ended, None)));
    assert_eq!(status_of(&path, "shown").unwrap().0, Status::Working);
    // Nothing left to end.
    assert_eq!(
        retention::end_ignored(&reader, &mut writer, &matcher, now, 10).unwrap(),
        0
    );

    // Soft: once the entry is removed, the session's next event brings it back.
    writer
        .append(&at("open", "o2", 6_000, "/ignored/a", Some(7)))
        .unwrap();
    assert_eq!(status_of(&path, "open").unwrap().0, Status::Working);

    // The store drops what the list matches, but never a synthetic end, which carries no folder.
    let mut store = Store::open(&path).unwrap();
    let dropped = store
        .append_all_with(
            &[at("open", "o3", 7_000, "/ignored/a", Some(7))],
            &mut IgnoringFolder,
        )
        .unwrap();
    assert!(dropped.is_empty());
}

/// INS-9 (Q40): the server's activity counts every valid batch as it arrives, a batch whose
/// events are all ignored included, and nothing else: the installer reads it to tell a Claude
/// Code that reports from one whose hooks do not run.
#[test]
fn activity_counts_valid_batches_even_when_their_events_are_ignored() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let ignore = Arc::new(Ignore::in_memory(None));
    ignore.set(&folders(&["/ignored/"])).unwrap();
    let server = IngestServer::bind(&config)
        .unwrap()
        .with_intake(LiveIntake::new(Arc::clone(&ignore)));
    let activity = server.activity();
    assert_eq!(activity.last_batch(), None);
    let server = start_server(server, &config, |_| {});

    let mut producer = UnixStream::connect(&server.socket).unwrap();
    producer.write_all(b"not json\n").unwrap();
    producer.flush().unwrap();
    let before = Timestamp::now();
    producer
        .write_all(&batch(vec![in_folder("hidden", "e1", "/ignored/task-1")]))
        .unwrap();
    drop(producer);

    let database = server.database.clone();
    let _ = server.stop();
    assert!(stored_ids(&database, "hidden").is_empty());
    let last = activity.last_batch().expect("the ignored batch arrived");
    assert!(last >= before, "{last:?} < {before:?}");
}

/// INS-9 (#211): the activity says when the server stopped, however `run` ended (it returned, or
/// its task was dropped), so the installer stops reading the silence that follows as sessions
/// that do not report.
#[test]
fn activity_says_when_the_server_stopped() {
    let dir = TempDir::new().unwrap();
    let returned = config(dir.path());
    let server = IngestServer::bind(&returned).unwrap();
    let activity = server.activity();
    let server = start_server(server, &returned, |_| {});
    drop(UnixStream::connect(&server.socket).unwrap());
    assert!(!activity.stopped());
    let _ = server.stop();
    assert!(activity.stopped());

    // A server whose task ends without returning.
    let dir = TempDir::new().unwrap();
    let dropped = config(dir.path());
    let server = IngestServer::bind(&dropped).unwrap();
    let activity = server.activity();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let task = runtime.spawn(server.run(|_| {}, std::future::pending()));
    drop(UnixStream::connect(&dropped.socket_path).unwrap());
    assert!(!activity.stopped());
    task.abort();
    assert!(runtime.block_on(task).unwrap_err().is_cancelled());
    assert!(activity.stopped());
}
