//! Recording when the user saw a session through the running server (ING-8, PRD 03 FR-18b): the
//! store thread saves it in order with the batches and reports the changed session, and a held
//! [`SeenWriter`] never keeps the server from shutting down.
//!
//! Every test runs in its own temporary directory. No test waits on a clock: a batch is known to
//! be committed when the change callback reports it.

mod common;

use std::sync::mpsc;
use std::time::Duration;

use nakama_core::ingest::{IngestServer, MarkSeenError, SeenWriter};
use nakama_core::reducer::SessionState;
use nakama_core::store::Store;
use nakama_schema::{EventBody, Timestamp, TurnFinished};
use tempfile::TempDir;

use common::{config, event, key, line, send, start_server};

/// How long a test waits for the store thread before it fails: only a dead server takes this long.
const LIMIT: Duration = Duration::from_secs(10);

/// A prompt at 1,000 µs and a turn that finished with a message at 2,000 µs, in session `s1`.
fn finished_turn() -> [Vec<u8>; 2] {
    let mut finished = event("s1", "e2", 2_000);
    finished.body = EventBody::TurnFinished(TurnFinished {
        last_message_preview: Some("Done.".to_owned()),
        ..TurnFinished::default()
    });
    [line(event("s1", "e1", 1_000)), line(finished)]
}

fn mark(
    runtime: &tokio::runtime::Runtime,
    writer: &SeenWriter,
    session: &str,
    micros: u64,
) -> bool {
    runtime
        .block_on(writer.mark_seen(key(session), Timestamp::from_micros(micros)))
        .expect("marked")
}

#[test]
fn seeing_a_session_is_saved_and_reported() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).expect("bind");
    let writer = server.seen_writer();
    let (report, changes) = mpsc::channel::<SessionState>();
    let running = start_server(server, &config, move |states| {
        for state in states {
            let _ = report.send(state.clone());
        }
    });

    // One connection per event, as the helper does; each is committed before the next is sent.
    for bytes in finished_turn() {
        send(&running.socket, &bytes);
        changes.recv_timeout(LIMIT).expect("committed");
    }
    let unread = Store::open(&running.database)
        .expect("open")
        .session(&key("s1"))
        .expect("read")
        .expect("stored");
    assert!(unread.unread());

    // Seen before the message came: still Unread, so nothing is reported.
    assert!(!mark(&running.runtime, &writer, "s1", 1_500));
    assert!(mark(&running.runtime, &writer, "s1", 2_500));
    let reported = changes.recv_timeout(LIMIT).expect("reported");
    assert!(!reported.unread());
    assert_eq!(reported.seen_at(), Some(Timestamp::from_micros(2_500)));

    // Nothing visible changes: seen at that time already, read already (the later time is
    // saved), or no such session. Nothing is reported, so marking read on every change cannot
    // loop.
    assert!(!mark(&running.runtime, &writer, "s1", 2_500));
    assert!(!mark(&running.runtime, &writer, "s1", 2_600));
    assert!(!mark(&running.runtime, &writer, "nope", 2_500));

    let (stats, _) = running.stop();
    assert_eq!(stats.batches, 2);
    assert!(changes.try_recv().is_err(), "only the change was reported");
    let stored = Store::open(&config.database_path)
        .expect("open")
        .session(&key("s1"))
        .expect("read")
        .expect("stored");
    assert_eq!(stored.seen_at(), Some(Timestamp::from_micros(2_600)));
    assert!(!stored.unread());
}

#[test]
fn a_held_writer_never_keeps_the_server_running() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).expect("bind");
    let writer = server.seen_writer();
    let running = start_server(server, &config, |_| {});
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    // Stops although `writer` is still held.
    let _ = running.stop();
    assert_eq!(
        runtime.block_on(writer.mark_seen(key("s1"), Timestamp::from_micros(1))),
        Err(MarkSeenError::Closed)
    );
}

#[test]
fn a_writer_taken_before_the_server_runs_waits_for_it() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).expect("bind");
    let writer = server.seen_writer();
    // Queued while the server is only bound: done once it runs.
    let early = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(writer.mark_seen(key("s1"), Timestamp::from_micros(1)))
    });
    let running = start_server(server, &config, |_| {});
    assert_eq!(
        early.join().expect("joined"),
        Ok(false),
        "no such session yet"
    );
    let _ = running.stop();

    // A server bound and dropped without running: nothing will ever take the job.
    let server = IngestServer::bind(&config).expect("bind");
    let writer = server.seen_writer();
    drop(server);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    assert_eq!(
        runtime.block_on(writer.mark_seen(key("s1"), Timestamp::from_micros(1))),
        Err(MarkSeenError::Closed)
    );
}
