//! Nakama's own events through the running server (RPL-2): an [`EventWriter`] queues them for the
//! store thread without waiting, they are stored and reported like any batch, and a held writer
//! never keeps the server from shutting down.
//!
//! Every test runs in its own temporary directory. No test waits on a clock: a batch is known to
//! be committed when the change callback reports it.

mod common;

use std::sync::mpsc;
use std::time::Duration;

use nakama_core::ingest::IngestServer;
use nakama_core::reducer::SessionState;
use nakama_schema::{EventBody, TurnFinished};
use tempfile::TempDir;

use common::{config, event, key, line, send, start_server};

/// How long a test waits for the store thread before it fails: only a dead server takes this long.
const LIMIT: Duration = Duration::from_secs(10);

#[test]
fn an_own_event_is_stored_and_reported() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).expect("bind");
    let writer = server.event_writer();
    let (report, changes) = mpsc::channel::<SessionState>();
    let running = start_server(server, &config, move |states| {
        for state in states {
            let _ = report.send(state.clone());
        }
    });

    send(&running.socket, &line(event("s1", "e1", 1_000)));
    let started = changes.recv_timeout(LIMIT).expect("committed");
    assert_eq!(started.key(), &key("s1"));

    let mut finished = event("s1", "own-1", 2_000);
    finished.body = EventBody::TurnFinished(TurnFinished::default());
    assert!(writer.write(vec![finished]));
    let reported = changes.recv_timeout(LIMIT).expect("reported");
    assert_eq!(reported.key(), &key("s1"));
    assert_ne!(reported.status(), started.status());

    // Stops although `writer` is still held; then nothing is written.
    let (stats, _) = running.stop();
    assert_eq!(stats.batches, 2);
    let mut late = event("s1", "own-2", 3_000);
    late.body = EventBody::TurnFinished(TurnFinished::default());
    assert!(!writer.write(vec![late]));
}
