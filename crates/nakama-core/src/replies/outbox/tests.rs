//! RPL-4's tests: which inbox prompts are Nakama's, and that a send is recorded before it is
//! posted and forgotten only when it cannot have arrived.

use std::io::Read;
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::thread;

use super::{CAPACITY, MATCH_SKEW, Outbox};
use crate::replies::message::{MAX_CHARS, MessageError};
use crate::transcript::{
    InboxMessage, ItemBody, Parser, PromptAuthor, SentMessages, TranscriptKind,
};

const SESSION: &str = "00000000-0000-4000-8000-0000000000c1";

/// The CLI fixture from probe CNV-P1, with two inbox prompts.
const CLI: &str = include_str!("../../transcript/fixtures/cli-conversation.jsonl");

fn message<'a>(session: Option<&'a str>, text: &'a str, at: Option<i64>) -> InboxMessage<'a> {
    InboxMessage {
        session_id: session,
        text,
        sent_at_ms: at,
        written_at_ms: None,
    }
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

#[test]
fn a_prompt_is_nakamas_when_a_record_names_its_session_and_text() {
    let outbox = Outbox::new();
    outbox.record(SESSION, "Run the tests", 10_000);
    let ours = |session, text, at| outbox.sent_by_nakama(&message(session, text, at));
    assert!(ours(Some(SESSION), "Run the tests", Some(10_200)));
    assert!(
        ours(Some(SESSION), "  Run the tests\n", Some(10_200)),
        "whitespace around it"
    );
    assert!(
        ours(Some(SESSION), "Run the tests", None),
        "no time to compare"
    );
    assert!(ours(
        Some(SESSION),
        "Run the tests",
        Some(10_000 - MATCH_SKEW)
    ));
    assert!(
        !ours(
            Some(SESSION),
            "Run the tests",
            Some(10_000 - MATCH_SKEW - 1)
        ),
        "before it"
    );
    assert!(
        !ours(Some("another"), "Run the tests", Some(10_200)),
        "another session"
    );
    assert!(!ours(None, "Run the tests", Some(10_200)), "no session");
    assert!(
        !ours(Some(SESSION), "Run the test", Some(10_200)),
        "another text"
    );
}

#[test]
fn the_written_time_counts_when_the_prompt_has_no_sent_time() {
    let outbox = Outbox::new();
    outbox.record(SESSION, "Hi", 10_000);
    let written = |at| InboxMessage {
        session_id: Some(SESSION),
        text: "Hi",
        sent_at_ms: None,
        written_at_ms: Some(at),
    };
    assert!(outbox.sent_by_nakama(&written(10_100)));
    assert!(!outbox.sent_by_nakama(&written(1_000)));
}

#[test]
fn matching_never_uses_a_record_up() {
    let outbox = Outbox::new();
    outbox.record(SESSION, "Again", 10_000);
    let again = message(Some(SESSION), "Again", Some(10_100));
    assert!(outbox.sent_by_nakama(&again));
    assert!(outbox.sent_by_nakama(&again), "a conversation opened later");
}

#[test]
fn a_session_s_records_are_listed_oldest_first() {
    let outbox = Outbox::new();
    outbox.record(SESSION, "old", 1_000);
    outbox.record("another", "theirs", 5_000);
    outbox.record(SESSION, "new", 5_000);
    let texts: Vec<String> = outbox
        .sent_to(SESSION)
        .into_iter()
        .map(|sent| sent.text)
        .collect();
    assert_eq!(texts, ["old", "new"]);
}

#[test]
fn only_the_newest_records_are_kept() {
    let outbox = Outbox::new();
    for n in 0..=CAPACITY {
        outbox.record(SESSION, &format!("message {n}"), 10_000);
    }
    let sent = outbox.sent();
    assert_eq!(sent.len(), CAPACITY);
    assert_eq!(sent[0].text, "message 1");
    assert!(!outbox.sent_by_nakama(&message(Some(SESSION), "message 0", None)));
    let ids: Vec<u64> = sent.iter().map(|sent| sent.id).collect();
    assert!(
        ids.windows(2).all(|pair| pair[0] < pair[1]),
        "unique and in order"
    );
}

#[test]
fn the_parser_marks_what_the_outbox_recorded() {
    let outbox = Arc::new(Outbox::new());
    outbox.record(
        SESSION,
        "Probe message: reply with the single word received.",
        1_796_292_000_000,
    );
    let mut parser = Parser::new(TranscriptKind::Session).with_sent_messages(outbox);
    parser.push_all(CLI.as_bytes());
    let marks: Vec<bool> = parser
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Prompt(prompt) => match &prompt.author {
                PromptAuthor::Inbox(inbox) => Some(inbox.sent_from_nakama),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(marks, [true, false]);
}

/// A listening socket named after this process, standing in for a session's inbox.
fn inbox() -> (tempfile::TempDir, String, UnixListener) {
    let dir = tempfile::tempdir().expect("temporary folder");
    let path = dir.path().join(format!("{}.sock", std::process::id()));
    let listener = UnixListener::bind(&path).expect("bind the inbox socket");
    let path = path.to_str().expect("a UTF-8 path").to_owned();
    (dir, path, listener)
}

#[test]
fn a_send_is_recorded_before_the_session_can_read_it() {
    let outbox = Arc::new(Outbox::new());
    let (_dir, path, listener) = inbox();
    let watching = Arc::clone(&outbox);
    let reader = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        // The session reads the line only now; the record must already be there.
        let recorded = watching.sent().len();
        let mut line = String::new();
        stream.read_to_string(&mut line).expect("the line");
        (recorded, line)
    });
    let sent = block_on(outbox.send(SESSION, Some(&path), Some(std::process::id()), "Hello"))
        .expect("sent");
    let (recorded, line) = reader.join().expect("the reader");
    assert_eq!(recorded, 1);
    assert!(line.contains("Hello"));
    assert_eq!(sent.text, "Hello");
    assert_eq!(sent.session_id, SESSION);
    assert_eq!(outbox.sent(), [sent]);
}

#[test]
fn a_send_that_cannot_have_arrived_is_forgotten() {
    let outbox = Outbox::new();
    let (dir, path, listener) = inbox();
    drop(listener);
    std::fs::remove_file(&path).expect("remove the socket");
    let pid = Some(std::process::id());
    let error = block_on(outbox.send(SESSION, Some(&path), pid, "Hello")).unwrap_err();
    assert!(matches!(error, MessageError::SocketMissing(_)), "{error}");
    let error = block_on(outbox.send(SESSION, None, pid, "Hello")).unwrap_err();
    assert!(matches!(error, MessageError::NoSocket), "{error}");
    let error = block_on(outbox.send(SESSION, Some(&path), pid, "  ")).unwrap_err();
    assert!(matches!(error, MessageError::Empty), "{error}");
    let long = "x".repeat(MAX_CHARS + 1);
    let error = block_on(outbox.send(SESSION, Some(&path), pid, &long)).unwrap_err();
    assert!(matches!(error, MessageError::TooLong), "{error}");
    assert!(outbox.sent().is_empty());
    drop(dir);
}

/// RPL-4 review: a connection refused for lack of permission (EACCES) wrote nothing, so its
/// record goes and cannot mark a later prompt with the same text as Nakama's.
#[test]
fn a_send_that_failed_before_writing_is_forgotten() {
    use std::os::unix::fs::PermissionsExt;
    let outbox = Outbox::new();
    let (_dir, path, _listener) = inbox();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
        .expect("take the socket's permissions away");
    let error =
        block_on(outbox.send(SESSION, Some(&path), Some(std::process::id()), "Hello")).unwrap_err();
    assert!(matches!(error, MessageError::Io(..)), "{error}");
    assert!(outbox.sent().is_empty());
}

#[test]
fn a_send_that_timed_out_keeps_its_record() {
    let outbox = Outbox::new();
    // Connections queue, but nobody reads: the longest message, larger than the socket's
    // buffers, never finishes writing. This relies on macOS's 8 KB local-socket buffers (CI runs
    // on macOS); on Linux, whose buffers are about 200 KB, the write would finish instead.
    let (_dir, path, _listener) = inbox();
    let text = "x".repeat(MAX_CHARS);
    let error =
        block_on(outbox.send(SESSION, Some(&path), Some(std::process::id()), &text)).unwrap_err();
    assert!(matches!(error, MessageError::TimedOut(_)), "{error}");
    assert_eq!(outbox.sent().len(), 1);
}
