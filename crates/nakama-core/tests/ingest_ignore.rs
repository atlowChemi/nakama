//! The ingest server with the app's intake (PRD 03 FR-17, FR-18, AC-9): an ignored session's
//! events are never stored nor reported as changed, and a change to the list applies to the next
//! batch, with no restart.

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use nakama_core::ignore::{Ignore, IgnoreList};
use nakama_core::ingest::{IngestServer, LiveIntake};
use nakama_schema::framing::encode_batch;
use nakama_schema::{Batch, Message, SessionEvent, Timestamp};
use tempfile::TempDir;

use common::{config, event, start_server, stored_ids};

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
