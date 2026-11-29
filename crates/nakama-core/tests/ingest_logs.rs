//! What the ingest server logs when it rejects a line: reason, size and peer, never the payload.
//!
//! In a test binary of its own: `tracing` caches whether a log call site is enabled the first time
//! it runs, process-wide, so a call site first reached by a test without a subscriber would stay
//! off for this one.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::thread;

use nakama_core::ingest::IngestServer;
use nakama_schema::Batch;
use nakama_schema::limits::MAX_LINE_BYTES;
use tempfile::TempDir;
use tokio::sync::oneshot;

use common::{SECRET, config, event, send};

/// A log sink for one test.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// Rejects are logged with reason, size and peer, and never with the payload (which may hold
// prompt previews), even where a schema error's own message would quote it.
#[test]
fn rejects_are_logged_with_reason_size_and_peer_but_no_payload() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = IngestServer::bind(&config).unwrap();
    let socket = config.socket_path.clone();

    let captured = Captured::default();
    let sink = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || sink.clone())
        .with_ansi(false)
        .finish();

    // One thread runs the whole server, so the thread-local subscriber sees every log line.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (shutdown, stop) = oneshot::channel::<()>();
    let producer = thread::spawn(move || {
        let mut oversized = format!("{{\"pad\":\"{SECRET}").into_bytes();
        oversized.resize(MAX_LINE_BYTES + 10, b'x');
        oversized.push(b'\n');
        send(&socket, &oversized);
        // The secret as a wrong-typed value and as an unknown tag: both appear in the schema
        // errors' own messages.
        let mut wrong_type = serde_json::to_value(Batch::from(event("s1", "e1", 1))).unwrap();
        wrong_type["messages"][0]["session"] = SECRET.into();
        send(&socket, format!("{wrong_type}\n").as_bytes());
        let mut wrong_tag = serde_json::to_value(Batch::from(event("s1", "e2", 2))).unwrap();
        wrong_tag["messages"][0]["body"]["kind"] = SECRET.into();
        send(&socket, format!("{wrong_tag}\n").as_bytes());
        send(&socket, format!("{SECRET} is not json\n").as_bytes());
        shutdown.send(()).unwrap();
    });
    let stats = tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(server.run(|_| {}, async move {
            let _ = stop.await;
        }))
    })
    .unwrap();
    producer.join().unwrap();

    assert_eq!(stats.rejected_too_long, 1);
    assert_eq!(stats.rejected_invalid, 3);
    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(
        !logs.contains(SECRET),
        "a log line holds the payload:\n{logs}"
    );
    let too_long = logs
        .lines()
        .find(|line| line.contains("reason=\"too_long\""))
        .unwrap_or_else(|| panic!("no too_long log line:\n{logs}"));
    assert!(too_long.contains("ERROR"), "{too_long}");
    assert!(
        too_long.contains(&format!("size={}", MAX_LINE_BYTES + 10)),
        "{too_long}"
    );
    assert!(
        too_long.contains(&format!("peer_pid={}", std::process::id())),
        "{too_long}"
    );
    assert!(too_long.contains("connection=1"), "{too_long}");
    assert_eq!(logs.matches("reason=\"schema\"").count(), 2, "{logs}");
    assert!(logs.contains("reason=\"not_json\""), "{logs}");
    assert!(logs.contains("at=/messages/0/session (type)"), "{logs}");
}
