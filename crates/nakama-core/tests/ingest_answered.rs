//! The ingest server answers a permission prompt that got no reminder (HKH-9): with Nakama's
//! `Notification` hook installed, a prompt with no reminder within the grace counts as answered,
//! and the session goes on Working; a reminded prompt stays Needs you; with the hook not
//! installed, nothing is answered.

mod common;

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nakama_core::answered::Reminders;
use nakama_core::ingest::IngestServer;
use nakama_core::reducer::Status;
use nakama_core::store::Store;
use nakama_schema::framing::encode_batch;
use nakama_schema::{
    AttentionRequest, AttentionRequested, Batch, EventBody, Message, SessionEvent, Timestamp,
    ToolStarted, TurnStarted,
};
use tempfile::TempDir;

use common::{config, event, key, start_server, stored_ids};

/// A short grace, so the test runs fast, with room for a loaded machine; the app's is 8 s.
const GRACE: Duration = Duration::from_secs(1);

/// Long enough for anything the server does on its own; only a broken server takes this long.
const LIMIT: Duration = Duration::from_secs(10);

const PROMPT: &str = "prompt-1";
const DIGEST: &str = "0123456789abcdef0123456789abcdef";

fn now() -> u64 {
    Timestamp::now().as_micros()
}

fn with(body: EventBody, id: &str, micros: u64) -> SessionEvent {
    SessionEvent {
        body,
        ..event("s", id, micros)
    }
}

/// A prompt, a call, and its `PermissionRequest`, stamped from now.
fn asked() -> Vec<SessionEvent> {
    asked_at(now())
}

/// [`asked`], stamped from `t`: the request at `t` + 2 µs.
fn asked_at(t: u64) -> Vec<SessionEvent> {
    vec![
        with(
            EventBody::TurnStarted(TurnStarted {
                prompt_id: Some(PROMPT.to_owned()),
                ..TurnStarted::default()
            }),
            "e1",
            t,
        ),
        with(
            EventBody::ToolStarted(ToolStarted {
                tool_use_id: Some("call-1".to_owned()),
                tool_name: "Bash".to_owned(),
                prompt_id: Some(PROMPT.to_owned()),
                input_digest: Some(DIGEST.to_owned()),
                ..ToolStarted::default()
            }),
            "e2",
            t + 1,
        ),
        with(
            EventBody::AttentionRequested(AttentionRequested {
                prompt_id: Some(PROMPT.to_owned()),
                input_digest: Some(DIGEST.to_owned()),
                ..AttentionRequested::new(AttentionRequest::Permission {
                    tool_name: Some("Bash".to_owned()),
                    summary: Some("sleep 30".to_owned()),
                    message: None,
                })
            }),
            "e3",
            t + 2,
        ),
    ]
}

/// The reminder of the request [`asked_at`] `t` stamped, 1 ms after it (6 s in Claude Code). Never
/// stamped from the clock: on a loaded machine that could tie with the request, and a reminder
/// joins only a request stamped before it.
fn reminder_after(t: u64) -> SessionEvent {
    with(
        EventBody::AttentionRequested(AttentionRequested {
            prompt_id: Some(PROMPT.to_owned()),
            reminder: true,
            ..AttentionRequested::new(AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: Some("Claude needs your permission to use Bash".to_owned()),
            })
        }),
        "e4",
        t + 1_000,
    )
}

fn send(socket: &Path, events: Vec<SessionEvent>) {
    let bytes = encode_batch(&Batch::new(events.into_iter().map(Message::from).collect())).unwrap();
    let mut producer = UnixStream::connect(socket).unwrap();
    producer.write_all(&bytes).unwrap();
}

fn status(database: &Path) -> Option<Status> {
    Some(
        Store::open(database)
            .unwrap()
            .session(&key("s"))
            .unwrap()?
            .status(),
    )
}

fn answered_ids(database: &Path) -> Vec<String> {
    stored_ids(database, "s")
        .into_iter()
        .filter(|id| id.starts_with("nakama-answered-"))
        .collect()
}

/// Starts a server answering after [`GRACE`], with prompts reminded or not; sends each status
/// the session changes to.
fn server(dir: &Path, reminded: bool) -> (common::Running, mpsc::Receiver<Status>) {
    let (running, statuses, _) = server_with_switch(dir, reminded);
    (running, statuses)
}

/// [`server`], also returning the switch, to turn on later.
fn server_with_switch(
    dir: &Path,
    reminded: bool,
) -> (common::Running, mpsc::Receiver<Status>, Reminders) {
    let mut config = config(dir);
    config.answer_unreminded = Some(GRACE);
    let server = IngestServer::bind(&config).unwrap();
    let reminders = server.reminders();
    reminders.set(reminded);
    let (sender, statuses) = mpsc::channel();
    let running = start_server(server, &config, move |states| {
        for state in states {
            let _ = sender.send(state.status());
        }
    });
    (running, statuses, reminders)
}

/// Waits for the session to change to `want`.
fn wait_for(changes: &mpsc::Receiver<Status>, want: Status) {
    let start = Instant::now();
    while start.elapsed() < LIMIT {
        if changes.recv_timeout(LIMIT).ok() == Some(want) {
            return;
        }
    }
    panic!("the session never became {want:?}");
}

#[test]
fn an_unreminded_prompt_is_answered_after_the_grace() {
    let dir = TempDir::new().unwrap();
    let (running, changes) = server(dir.path(), true);
    let sent = Instant::now();
    send(&running.socket, asked());
    wait_for(&changes, Status::NeedsYou);
    wait_for(&changes, Status::Working);
    assert!(sent.elapsed() >= GRACE, "answered before the grace");
    let database = running.database.clone();
    running.stop();
    assert_eq!(status(&database), Some(Status::Working));
    assert_eq!(answered_ids(&database).len(), 1);
}

#[test]
fn a_reminded_prompt_stays_needs_you() {
    let dir = TempDir::new().unwrap();
    let (running, changes) = server(dir.path(), true);
    let t = now();
    let mut events = asked_at(t);
    events.push(reminder_after(t));
    send(&running.socket, events);
    wait_for(&changes, Status::NeedsYou);
    assert!(changes.recv_timeout(GRACE * 4).is_err(), "nothing changes");
    let database = running.database.clone();
    running.stop();
    assert_eq!(status(&database), Some(Status::NeedsYou));
    assert!(answered_ids(&database).is_empty());
}

#[test]
fn nothing_is_answered_without_the_reminder_hook() {
    let dir = TempDir::new().unwrap();
    let (running, changes) = server(dir.path(), false);
    send(&running.socket, asked());
    wait_for(&changes, Status::NeedsYou);
    assert!(changes.recv_timeout(GRACE * 4).is_err(), "nothing changes");
    let database = running.database.clone();
    running.stop();
    assert_eq!(status(&database), Some(Status::NeedsYou));
    assert!(answered_ids(&database).is_empty());
}

#[test]
fn a_prompt_waiting_at_startup_is_answered() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    std::fs::create_dir_all(config.database_path.parent().unwrap()).unwrap();
    let mut store = Store::open(&config.database_path).unwrap();
    store.append_all(&asked()).unwrap();
    drop(store);

    let (running, changes) = server(dir.path(), true);
    wait_for(&changes, Status::Working);
    let database = running.database.clone();
    running.stop();
    assert_eq!(answered_ids(&database).len(), 1);
}

#[test]
fn a_prompt_waiting_at_startup_is_answered_once_the_switch_turns_on() {
    // The app turns the switch on only after its launch check, after the store thread has read
    // the stored sessions: they must still be answered then.
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    std::fs::create_dir_all(config.database_path.parent().unwrap()).unwrap();
    let mut store = Store::open(&config.database_path).unwrap();
    store.append_all(&asked()).unwrap();
    drop(store);

    let (running, changes, reminders) = server_with_switch(dir.path(), false);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(status(&running.database), Some(Status::NeedsYou));
    reminders.set(true);
    wait_for(&changes, Status::Working);
    let database = running.database.clone();
    running.stop();
    assert_eq!(answered_ids(&database).len(), 1);
}

#[test]
fn a_prompt_that_arrives_before_the_switch_turns_on_is_answered_then() {
    let dir = TempDir::new().unwrap();
    let (running, changes, reminders) = server_with_switch(dir.path(), false);
    send(&running.socket, asked());
    wait_for(&changes, Status::NeedsYou);
    // Past its grace, with the switch still off: nothing yet.
    assert!(changes.recv_timeout(GRACE * 2).is_err(), "nothing changes");
    reminders.set(true);
    wait_for(&changes, Status::Working);
    let database = running.database.clone();
    running.stop();
    assert_eq!(answered_ids(&database).len(), 1);
}
