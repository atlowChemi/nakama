//! Ingest server tests (PRD 03 AC-1, AC-7, AC-8): socket and directory modes, single instance,
//! stale sockets, the line cap, validation rejects, and ten concurrent producers losing nothing.
//! What a reject logs is tested in `ingest_logs.rs`.
//!
//! Every test runs in its own temporary directory: none touches `~/.nakama` or the real support
//! directory. No test waits on a clock. Producers finish writing and close their connections, then
//! the server is shut down; shutdown accepts every connection still queued and commits every batch
//! before it returns, so the database is complete when the test reads it.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::{Duration, Instant};

use nakama_core::ingest::{IngestError, IngestServer, lock_path};
use nakama_core::reducer::SessionState;
use nakama_core::store::Store;
use nakama_schema::limits::MAX_LINE_BYTES;
use nakama_schema::{Batch, EventBody, SCHEMA_VERSION};
use tempfile::TempDir;
use tokio::sync::oneshot;

use common::{
    SECRET, config, connect_retrying, event, event_with, key, line, mode, send, send_retrying,
    start, start_with, stored_ids,
};

// AC-1: the socket is 0600 in a 0700 directory, and the same user can connect.
#[test]
fn socket_is_user_only_and_accepts_the_same_user() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let socket_dir = config.socket_path.parent().unwrap();
    assert_eq!(mode(socket_dir), 0o700);
    assert!(
        fs::symlink_metadata(&config.socket_path)
            .unwrap()
            .file_type()
            .is_socket()
    );
    assert_eq!(mode(&config.socket_path), 0o600);
    assert_eq!(mode(&lock_path(&config.socket_path)), 0o600);
    assert_eq!(mode(config.database_path.parent().unwrap()), 0o700);

    send(&server.socket, &line(event("s1", "e1", 1)));
    let database = server.database.clone();
    let (stats, changes) = server.stop();
    assert_eq!(stats.batches, 1);
    assert_eq!(stored_ids(&database, "s1"), ["e1"]);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].key(), &key("s1"));
}

#[test]
fn an_existing_socket_directory_is_made_private() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let socket_dir = config.socket_path.parent().unwrap();
    fs::create_dir_all(socket_dir).unwrap();
    fs::set_permissions(socket_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let server = start(&config);
    assert_eq!(mode(socket_dir), 0o700);
    server.stop();
}

// FR-2: a second instance is refused while the first runs, and the first is untouched.
#[test]
fn a_second_instance_is_refused_and_the_first_keeps_working() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let first = start(&config);

    let second = IngestServer::bind(&config);
    assert!(
        matches!(&second, Err(IngestError::AlreadyRunning { socket_path }) if *socket_path == config.socket_path),
        "{second:?}"
    );
    drop(second);
    assert!(
        config.socket_path.exists(),
        "the second instance removed the live socket"
    );

    send(&first.socket, &line(event("s1", "e1", 1)));
    let (stats, _) = first.stop();
    assert_eq!(stats.batches, 1);
    assert_eq!(stored_ids(&config.database_path, "s1"), ["e1"]);
}

// A live socket owned by something that does not hold the lock is not stolen either.
#[test]
fn a_live_socket_without_the_lock_is_not_taken_over() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    fs::create_dir_all(config.socket_path.parent().unwrap()).unwrap();
    let _other = UnixListener::bind(&config.socket_path).unwrap();

    let result = IngestServer::bind(&config);
    assert!(
        matches!(result, Err(IngestError::AlreadyRunning { .. })),
        "{result:?}"
    );
    assert!(config.socket_path.exists());
}

// FR-2: a socket file left by a crashed run is replaced.
#[test]
fn a_stale_socket_is_replaced() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    fs::create_dir_all(config.socket_path.parent().unwrap()).unwrap();
    // Dropping a std listener closes it but leaves its file: a crashed server's leftover.
    drop(UnixListener::bind(&config.socket_path).unwrap());
    assert!(config.socket_path.exists());

    let server = start(&config);
    send(&server.socket, &line(event("s1", "e1", 1)));
    let (stats, _) = server.stop();
    assert_eq!(stats.batches, 1);
}

#[test]
fn a_file_that_is_not_a_socket_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    fs::create_dir_all(config.socket_path.parent().unwrap()).unwrap();
    fs::write(&config.socket_path, "not a socket").unwrap();

    let result = IngestServer::bind(&config);
    assert!(
        matches!(result, Err(IngestError::SocketPathOccupied { .. })),
        "{result:?}"
    );
    assert_eq!(
        fs::read_to_string(&config.socket_path).unwrap(),
        "not a socket"
    );
}

#[test]
fn shutdown_removes_the_socket_and_releases_the_lock() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    start(&config).stop();
    assert!(!config.socket_path.exists());
    // The lock is free again: a new server starts.
    start(&config).stop();
}

// Q30 (AC-7 as updated): a line over 16 MiB is dropped and logged; the next line on the same
// connection and the next connection still work.
#[test]
fn a_line_over_the_cap_is_dropped_and_the_next_line_and_connection_work() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let mut oversized = format!("{{\"messages\":[],\"pad\":\"{SECRET}").into_bytes();
    oversized.resize(MAX_LINE_BYTES + 1, b'x');
    oversized.push(b'\n');
    let mut stream = UnixStream::connect(&server.socket).unwrap();
    stream.write_all(&oversized).unwrap();
    stream
        .write_all(&line(event("s1", "after-on-same", 1)))
        .unwrap();
    drop(stream);
    send(&server.socket, &line(event("s1", "next-connection", 2)));

    let (stats, _) = server.stop();
    assert_eq!(stats.rejected_too_long, 1);
    assert_eq!(stats.rejected_invalid, 0);
    assert_eq!(stats.batches, 2);
    // The two connections race, so the order between them is not fixed.
    let mut stored = stored_ids(&config.database_path, "s1");
    stored.sort();
    assert_eq!(stored, ["after-on-same", "next-connection"]);
}

// Q30: nothing below the cap is rejected for its size, such as a 2 MiB batch (the old AC-7 size).
#[test]
fn a_two_mib_batch_is_stored_whole() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);
    let preview = "p".repeat(2 * 1024 * 1024);
    send(
        &server.socket,
        &line(event_with("s1", "big", 1, Some(preview.clone()))),
    );
    let (stats, _) = server.stop();
    assert_eq!(stats.batches, 1);
    let events = Store::open(&config.database_path)
        .unwrap()
        .events(&key("s1"))
        .unwrap();
    let EventBody::TurnStarted(body) = &events[0].body else {
        panic!("wrong body");
    };
    assert_eq!(body.prompt_preview.as_deref(), Some(preview.as_str()));
}

// FR-3, FR-4: invalid lines are rejected without affecting the connection or others.
#[test]
fn invalid_lines_are_rejected_and_valid_ones_around_them_stored() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let mut stream = UnixStream::connect(&server.socket).unwrap();
    stream.write_all(b"not json\n").unwrap();
    stream.write_all(b"\n  \r\n").unwrap(); // Blank lines are skipped, not rejected.
    stream
        .write_all(br#"{"messages":[{"type":"session_event","kind":"nope"}]}"#)
        .unwrap();
    stream.write_all(b"\n").unwrap();
    let mut newer = serde_json::to_value(Batch::from(event("s1", "newer", 1))).unwrap();
    newer["messages"][0]["schema_version"] = (SCHEMA_VERSION + 1).into();
    stream.write_all(format!("{newer}\n").as_bytes()).unwrap();
    stream.write_all(&line(event("s1", "good", 2))).unwrap();
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!(stats.rejected_invalid, 3);
    assert_eq!(stats.batches, 1);
    assert_eq!(stored_ids(&config.database_path, "s1"), ["good"]);
}

// A panic in the change callback (where ING-4 emits to the UI) is caught: its batch is stored,
// and the store thread goes on storing every later batch.
#[test]
fn a_panicking_change_callback_does_not_stop_ingest() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let mut calls = 0;
    let server = start_with(&config, move |_| {
        calls += 1;
        assert!(calls != 1, "the first change callback panics");
    });
    for index in 0..6 {
        send(
            &server.socket,
            &line(event(&format!("s{index}"), &format!("e{index}"), 1)),
        );
    }
    let (stats, changes) = server.stop();
    assert_eq!(stats.on_change_panics, 1);
    assert_eq!(stats.batches, 6);
    assert_eq!(stats.batches_lost, 0);
    assert_eq!(changes.len(), 6);
    for index in 0..6 {
        assert_eq!(
            stored_ids(&config.database_path, &format!("s{index}")),
            [format!("e{index}")]
        );
    }
}

// With the connection cap reached, a new producer waits in the kernel's queue until an open
// connection closes, so the memory partial lines can hold stays bounded. No clock: the order in
// which sessions are committed shows which connection was served when.
#[test]
fn connections_over_the_cap_wait_for_a_free_slot() {
    let dir = TempDir::new().unwrap();
    let mut config = config(dir.path());
    config.max_connections = 2;
    let (committed, commits) = std::sync::mpsc::channel::<String>();
    let server = start_with(&config, move |changed| {
        for state in changed {
            committed.send(state.key().id.clone()).unwrap();
        }
    });

    // Two connections take both slots; the kernel hands them to the server first.
    let mut first = UnixStream::connect(&server.socket).unwrap();
    let second = UnixStream::connect(&server.socket).unwrap();
    // A third producer sends at once, but is not served while both slots are taken.
    let mut third = UnixStream::connect(&server.socket).unwrap();
    third.write_all(&line(event("third", "e3", 1))).unwrap();
    drop(third);
    // The first connection sends and closes. Its slot frees only after its batch is committed,
    // and the second connection keeps the other slot.
    first.write_all(&line(event("first", "e1", 1))).unwrap();
    drop(first);
    let order = [
        commits.recv_timeout(RECV_LIMIT).unwrap(),
        commits.recv_timeout(RECV_LIMIT).unwrap(),
    ];
    drop(second);

    let (stats, _) = server.stop();
    assert_eq!(order, ["first", "third"]);
    assert_eq!(stats.connections, 3);
    assert_eq!(stats.batches, 2);
}

/// How long a test waits for a commit it knows is coming before it fails, instead of hanging.
const RECV_LIMIT: Duration = Duration::from_secs(30);

// A partial line that stops arriving closes its connection after the progress timeout, while a
// connection idle between lines is kept however long it waits. Runs in virtual time: the paused
// clock jumps to the next timer whenever the server has nothing else to do.
#[test]
fn a_stalled_partial_line_is_dropped_but_an_idle_connection_is_kept() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).unwrap();
    let (shutdown, stop) = oneshot::channel::<()>();
    let (idle_for, idled) = std::sync::mpsc::channel::<Duration>();
    let timeout = config.line_progress_timeout;
    let runner = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(async move {
            let begun = tokio::time::Instant::now();
            let server = tokio::spawn(server.run(|_| {}, async move {
                let _ = stop.await;
            }));
            // Virtual time passes only while the server waits; record how much did.
            let stats = server.await.unwrap().unwrap();
            idle_for.send(begun.elapsed()).unwrap();
            stats
        })
    });

    let mut idle = UnixStream::connect(&config.socket_path).unwrap();
    let mut stalled = UnixStream::connect(&config.socket_path).unwrap();
    stalled.write_all(br#"{"messages":[{"type":"#).unwrap();
    // The server closes the stalled connection: reading it ends.
    let mut rest = Vec::new();
    std::io::Read::read_to_end(&mut stalled, &mut rest).unwrap();
    assert!(rest.is_empty());
    // The idle connection outlived the timeout and still works.
    idle.write_all(&line(event("s1", "after-idle", 1))).unwrap();
    drop(idle);
    send(&config.socket_path, &line(event("s1", "next", 2)));
    shutdown.send(()).unwrap();
    let stats = runner.join().unwrap();

    assert!(idled.recv().unwrap() >= timeout);
    assert_eq!(stats.stalled, 1);
    assert_eq!(stats.batches, 2);
    let mut stored = stored_ids(&config.database_path, "s1");
    stored.sort();
    assert_eq!(stored, ["after-idle", "next"]);
}

/// Producers in the load test.
const PRODUCERS: usize = 10;

/// Events each producer sends.
const EVENTS_PER_PRODUCER: usize = 200;

// AC-8: ten concurrent producers, sending as fast as they can (well over 1,000 events per second
// in all), lose nothing. Half connect once per event, as the hook helper does; half send every
// event on one connection. Nothing waits on a clock: the rate is printed, not asserted.
//
// A producer that connects once per event retries while the kernel refuses it: in a tight loop it
// can get 128 connections (the macOS backlog cap) ahead of the accept loop for a moment. Every
// connection the kernel accepted must arrive.
#[test]
fn ten_concurrent_producers_lose_nothing() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let begun = Instant::now();
    let producers: Vec<_> = (0..PRODUCERS)
        .map(|producer| {
            let socket = server.socket.clone();
            thread::spawn(move || {
                let session = format!("s{producer}");
                let lines = (0..EVENTS_PER_PRODUCER).map(|index| {
                    let micros = u64::try_from(index).unwrap() + 1;
                    line(event(&session, &format!("{session}-e{index}"), micros))
                });
                if producer % 2 == 0 {
                    lines.map(|line| send_retrying(&socket, &line)).sum()
                } else {
                    let (mut stream, refused) = connect_retrying(&socket);
                    for line in lines {
                        stream.write_all(&line).unwrap();
                    }
                    refused
                }
            })
        })
        .collect();
    let refused: u64 = producers
        .into_iter()
        .map(|producer| producer.join().unwrap())
        .sum();
    let sent = begun.elapsed();
    let database = server.database.clone();
    let (stats, changes) = server.stop();
    let total = PRODUCERS * EVENTS_PER_PRODUCER;
    #[allow(
        clippy::cast_precision_loss,
        reason = "an approximate rate for the test output"
    )]
    let rate = total as f64 / begun.elapsed().as_secs_f64();
    eprintln!(
        "{total} events sent in {sent:?} ({refused} connects refused and retried), all stored at \
         {rate:.0} events per second"
    );

    assert_eq!(stats.events, u64::try_from(total).unwrap());
    assert_eq!(stats.batches, u64::try_from(total).unwrap());
    assert_eq!(stats.rejected_too_long + stats.rejected_invalid, 0);
    assert_eq!(stats.store_errors, 0);
    let store = Store::open(&database).unwrap();
    let mut last_change: BTreeMap<String, &SessionState> = BTreeMap::new();
    for state in &changes {
        last_change.insert(state.key().id.clone(), state);
    }
    // Every committed batch reported its session's change.
    assert_eq!(changes.len(), total);
    assert_eq!(last_change.len(), PRODUCERS);
    for producer in 0..PRODUCERS {
        let session = format!("s{producer}");
        let expected: Vec<String> = (0..EVENTS_PER_PRODUCER)
            .map(|index| format!("{session}-e{index}"))
            .collect();
        let mut stored = stored_ids(&database, &session);
        if producer % 2 == 1 {
            // One connection's batches are stored in the order they were sent.
            assert_eq!(stored, expected, "{session}");
        } else {
            // Separate connections race, as separate hook processes do; the reducer orders them.
            stored.sort_by_key(|id| id.rsplit_once("-e").unwrap().1.parse::<usize>().unwrap());
            assert_eq!(stored, expected, "{session}");
        }
        // The last change reported is the stored state.
        let stored_state = store.session(&key(&session)).unwrap().unwrap();
        assert_eq!(last_change[&session], &stored_state, "{session}");
    }
}
