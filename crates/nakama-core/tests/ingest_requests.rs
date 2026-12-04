//! Requests through the ingest server (PRD 02 FR-9 and AC-7, spec question Q2): a request's batch
//! is stored and answered with exactly one response line on its connection; a producer that hangs
//! up or times out drops its request cleanly; an invalid request is still answered; and a batch
//! without a request, as the hook helper has always sent, gets nothing back.
//!
//! Every server runs in its own temporary directory: none touches `~/.nakama` or the real support
//! directory.

mod common;

use std::io::{BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use nakama_core::ingest::{IngestServer, Responder, ResponseFuture, Unanswered};
use nakama_schema::framing::{encode_batch, read_response};
use nakama_schema::{
    AttentionRequest, AttentionRequested, Batch, Decision, EventBody, Message, PermissionDecision,
    PermissionDecisionRequest, RejectReason, Request, RequestBody, Response, ResponseBody,
    SCHEMA_VERSION, SessionEvent,
};
use tempfile::TempDir;

use common::{config, event, line, start, start_server, stored_ids};

/// How long a test waits for something that should happen at once. Only a broken server comes
/// near it; it turns a hang into a failure.
const PATIENCE: Duration = Duration::from_secs(30);

fn attention(session: &str, id: &str) -> SessionEvent {
    let mut attention = event(session, id, 10);
    attention.body =
        EventBody::AttentionRequested(AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("cargo clean".to_owned()),
            message: None,
        }));
    attention
}

fn request(id: &str, timeout: Duration) -> Request {
    Request {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timeout_ms: u32::try_from(timeout.as_millis()).expect("fits"),
        body: RequestBody::PermissionDecision(PermissionDecisionRequest {
            event_id: "attention".to_owned(),
        }),
    }
}

/// A permission request as the helper will send it: the attention event and the request.
fn permission_request(session: &str, id: &str, timeout: Duration) -> Batch {
    Batch::with_request(
        vec![attention(session, "attention").into()],
        request(id, timeout),
    )
}

/// Connects and writes `batch`, keeping the connection open for the answer.
fn send_request(socket: &std::path::Path, batch: &Batch) -> UnixStream {
    let mut stream = UnixStream::connect(socket).expect("connect");
    stream
        .write_all(&encode_batch(batch).expect("encode"))
        .expect("write");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream
}

/// Closes the producer's side and returns everything the app wrote after what was read so far:
/// nothing, if the app wrote exactly the lines read.
fn rest_after_close(stream: &UnixStream, reader: &mut BufReader<&UnixStream>) -> Vec<u8> {
    stream.shutdown(Shutdown::Write).expect("shutdown");
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).expect("read to the end");
    rest
}

fn decision(decision: Decision) -> ResponseBody {
    ResponseBody::PermissionDecision(PermissionDecision { decision })
}

/// What a responder was asked: each request with its batch's messages.
type Asked = Arc<Mutex<Vec<(Request, Vec<Message>)>>>;

/// A responder that answers `allow` and records what it was asked.
fn allowing(seen: Asked) -> impl Fn(Request, Vec<Message>) -> ResponseFuture + Send + Sync {
    move |request, messages| {
        seen.lock().expect("seen").push((request, messages));
        Box::pin(std::future::ready(decision(Decision::Allow)))
    }
}

/// How long a test gives the server to notice something that should happen at once (a hang-up,
/// a timeout of a few milliseconds), well under every request's own timeout in these tests.
const PROMPTLY: Duration = Duration::from_secs(5);

/// A request timeout far beyond [`PATIENCE`], so a test that sees a request dropped knows the
/// server noticed something else first.
const LONG: Duration = Duration::from_secs(300);

/// Tells its channel when the future it is in is dropped.
struct DropSignal(mpsc::Sender<()>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// A responder that never answers, and the channels that say when it was asked, when its
/// future was dropped, and why ([`Responder::unanswered`]).
struct Pending {
    asked: mpsc::Receiver<()>,
    dropped: mpsc::Receiver<()>,
    why: mpsc::Receiver<Unanswered>,
}

/// The responder half of [`Pending`].
struct NeverAnswers {
    senders: Mutex<(mpsc::Sender<()>, mpsc::Sender<()>, mpsc::Sender<Unanswered>)>,
}

impl Responder for NeverAnswers {
    fn respond(&self, _: Request, _: Vec<Message>) -> ResponseFuture {
        let (asked, dropped, _) = &*self.senders.lock().expect("senders");
        asked.send(()).expect("test running");
        let signal = DropSignal(dropped.clone());
        Box::pin(async move {
            let _signal = signal;
            std::future::pending::<ResponseBody>().await
        })
    }

    fn unanswered(&self, _: &Request, why: Unanswered) {
        let (_, _, reason) = &*self.senders.lock().expect("senders");
        let _ = reason.send(why);
    }
}

impl Pending {
    fn new() -> (Self, NeverAnswers) {
        let (asked_tx, asked) = mpsc::channel();
        let (dropped_tx, dropped) = mpsc::channel();
        let (why_tx, why) = mpsc::channel();
        let responder = NeverAnswers {
            senders: Mutex::new((asked_tx, dropped_tx, why_tx)),
        };
        (
            Self {
                asked,
                dropped,
                why,
            },
            responder,
        )
    }

    fn was_asked(&self) {
        self.asked
            .recv_timeout(PATIENCE)
            .expect("the responder was asked");
    }

    /// Fails unless the request's future is dropped within [`PROMPTLY`].
    fn is_dropped_promptly(&self) {
        self.dropped
            .recv_timeout(PROMPTLY)
            .expect("the request was dropped promptly");
    }

    /// Fails unless the request's future is dropped within [`PROMPTLY`] and the responder is told
    /// it was for `why`.
    fn is_dropped_promptly_for(&self, why: Unanswered) {
        self.is_dropped_promptly();
        let told = self.why.recv_timeout(PROMPTLY).expect("told why");
        assert_eq!(told, why);
    }
}

/// A server for `config` answering with a responder that never answers.
fn start_pending(config: &nakama_core::ingest::IngestConfig) -> (common::Running, Pending) {
    let (pending, responder) = Pending::new();
    let server = IngestServer::bind(config)
        .expect("bind")
        .with_responder(responder);
    (start_server(server, config, |_| {}), pending)
}

// AC-7 through the server: a request gets exactly one response line, carrying its id, after its
// batch is stored; the responder sees the request and its messages.
#[test]
fn a_request_is_stored_then_answered_with_exactly_one_line() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = IngestServer::bind(&config)
        .expect("bind")
        .with_responder(allowing(Arc::clone(&seen)));
    let server = start_server(server, &config, |_| {});

    let batch = permission_request("s1", "request-1", PATIENCE);
    let stream = send_request(&server.socket, &batch);
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(
        response,
        Response {
            schema_version: SCHEMA_VERSION,
            id: "request-1".to_owned(),
            body: decision(Decision::Allow),
        }
    );
    // The batch was committed before the answer.
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!(
        (stats.batches, stats.responses, stats.requests_dropped),
        (1, 1, 0)
    );
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 1);
    assert_eq!(Some(&seen[0].0), batch.request.as_ref());
    assert_eq!(seen[0].1, batch.messages);
}

// Several batches, then a request, then more batches, on one connection: all stored in order, and
// exactly one line comes back.
#[test]
fn batches_around_a_request_on_one_connection_are_all_stored() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = IngestServer::bind(&config)
        .expect("bind")
        .with_responder(allowing(seen));
    let server = start_server(server, &config, |_| {});

    let mut stream = UnixStream::connect(&server.socket).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream.write_all(&line(event("s1", "before-1", 1))).unwrap();
    stream.write_all(&line(event("s1", "before-2", 2))).unwrap();
    stream
        .write_all(&encode_batch(&permission_request("s1", "request-1", PATIENCE)).unwrap())
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(response.id, "request-1");
    (&stream)
        .write_all(&line(event("s1", "after", 20)))
        .unwrap();
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.batches, stats.responses), (4, 1));
    assert_eq!(
        stored_ids(&config.database_path, "s1"),
        ["before-1", "before-2", "attention", "after"]
    );
}

// Without a responder, a request is rejected at once as unsupported, so the producer does not
// wait out its timeout.
#[test]
fn without_a_responder_a_request_is_rejected_at_once() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let stream = send_request(
        &server.socket,
        &permission_request("s1", "request-1", PATIENCE),
    );
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(response.id, "request-1");
    let ResponseBody::Rejected(rejection) = response.body else {
        panic!("not rejected: {response:?}");
    };
    assert_eq!(rejection.reason, RejectReason::Unsupported);
    assert!(
        rejection.message.contains("permission_decision"),
        "{}",
        rejection.message
    );
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.batches, stats.responses), (1, 1));
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
}

// A producer that times out closes cleanly: it closes the connection, and the server notices at
// once, long before the request's own timeout, drops the request's future (the responder's signal
// that nobody waits any more) and writes nothing. The batch stays stored.
#[test]
fn a_producer_that_hangs_up_drops_its_request() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (server, pending) = start_pending(&config);

    let stream = send_request(&server.socket, &permission_request("s1", "request-1", LONG));
    pending.was_asked();
    // The producer's own timeout passes: it gives up and closes.
    stream
        .set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let error = read_response(&mut BufReader::new(&stream)).expect_err("no answer");
    assert!(error.is_timeout(), "{error}");
    drop(stream);
    pending.is_dropped_promptly_for(Unanswered::HungUp);

    let (stats, _) = server.stop();
    assert_eq!((stats.responses, stats.requests_dropped), (0, 1));
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
}

// A producer that sends more right behind its request breaks the protocol: the server must still
// notice, not stop watching. Request and next batch in one write, then a close: the request is
// dropped at once, and the batch behind it is not read.
#[test]
fn bytes_behind_a_request_then_a_close_drop_it_at_once() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (server, pending) = start_pending(&config);

    let mut bytes = encode_batch(&permission_request("s1", "request-1", LONG)).unwrap();
    bytes.extend_from_slice(&line(event("s1", "behind", 20)));
    let mut stream = UnixStream::connect(&server.socket).expect("connect");
    stream.write_all(&bytes).unwrap();
    drop(stream);
    pending.is_dropped_promptly();

    let (stats, _) = server.stop();
    assert_eq!(stats.requests_dropped, 1);
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
}

// A producer that sends more before its answer and keeps reading is told why: the request is
// rejected as invalid, and the connection closed.
#[test]
fn bytes_before_the_answer_reject_the_request_and_close() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (server, pending) = start_pending(&config);

    let stream = send_request(&server.socket, &permission_request("s1", "request-1", LONG));
    pending.was_asked();
    (&stream)
        .write_all(&line(event("s1", "early", 20)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(response.id, "request-1");
    let ResponseBody::Rejected(rejection) = response.body else {
        panic!("not rejected: {response:?}");
    };
    assert_eq!(rejection.reason, RejectReason::Invalid);
    pending.is_dropped_promptly_for(Unanswered::Pipelined);
    // The server closed the connection: the stream ends without the producer closing it.
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).expect("the server closed");
    assert!(rest.is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.responses, stats.requests_dropped), (1, 0));
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
}

// When the request's own timeout passes first, the server drops it and writes nothing, and the
// connection reads on.
#[test]
fn a_request_past_its_timeout_is_dropped_unanswered() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (server, pending) = start_pending(&config);

    let stream = send_request(
        &server.socket,
        &permission_request("s1", "request-1", Duration::from_millis(1)),
    );
    pending.is_dropped_promptly_for(Unanswered::TimedOut);
    // The connection still reads: this batch is stored after the request is dropped.
    (&stream)
        .write_all(&line(event("s1", "later", 20)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    assert!(
        rest_after_close(&stream, &mut reader).is_empty(),
        "nothing written"
    );
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.responses, stats.requests_dropped), (0, 1));
    assert_eq!(
        stored_ids(&config.database_path, "s1"),
        ["attention", "later"]
    );
}

// A request may not wait longer than the app's ceiling, whatever it asks: the longest
// `timeout_ms` is clamped to `max_request_wait`.
#[test]
fn a_request_waits_no_longer_than_the_ceiling() {
    let dir = TempDir::new().unwrap();
    let mut config = config(dir.path());
    config.max_request_wait = Duration::from_millis(20);
    let (server, pending) = start_pending(&config);

    let mut batch = permission_request("s1", "request-1", LONG);
    batch.request.as_mut().expect("a request").timeout_ms = u32::MAX;
    let stream = send_request(&server.socket, &batch);
    pending.is_dropped_promptly_for(Unanswered::TimedOut);
    let mut reader = BufReader::new(&stream);
    assert!(
        rest_after_close(&stream, &mut reader).is_empty(),
        "nothing written"
    );
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.responses, stats.requests_dropped), (0, 1));
}

// When the store cannot commit a request's batch, the request is answered `unavailable`, without
// asking the responder, and the connection goes on.
#[test]
fn a_request_whose_batch_cannot_be_stored_is_answered_unavailable() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = IngestServer::bind(&config)
        .expect("bind")
        .with_responder(allowing(Arc::clone(&seen)));
    let server = start_server(server, &config, |_| {});
    // Every insert into the events table fails from here on.
    rusqlite::Connection::open(&config.database_path)
        .expect("open")
        .execute_batch(
            "CREATE TRIGGER fail_inserts BEFORE INSERT ON events \
             BEGIN SELECT RAISE(ABORT, 'test: inserts fail'); END;",
        )
        .expect("trigger");

    let stream = send_request(&server.socket, &permission_request("s1", "request-1", LONG));
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(response.id, "request-1");
    let ResponseBody::Rejected(rejection) = response.body else {
        panic!("not rejected: {response:?}");
    };
    assert_eq!(rejection.reason, RejectReason::Unavailable);
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.store_errors, stats.responses), (1, 1));
    assert!(
        seen.lock().expect("seen").is_empty(),
        "the responder was not asked"
    );
}

// Schema validation applies to requests: a request of an unknown kind rejects the line, which is
// still answered, with `invalid`, so the producer is not left waiting. Its events are not stored.
#[test]
fn an_invalid_request_is_answered_as_invalid() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let mut line = serde_json::to_value(permission_request("s1", "request-1", PATIENCE)).unwrap();
    line["request"]["body"]["kind"] = "approve_all".into();
    let mut stream = UnixStream::connect(&server.socket).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream.write_all(format!("{line}\n").as_bytes()).unwrap();
    let mut reader = BufReader::new(&stream);
    let response = read_response(&mut reader).expect("a response");
    assert_eq!(response.id, "request-1");
    let ResponseBody::Rejected(rejection) = response.body else {
        panic!("not rejected: {response:?}");
    };
    assert_eq!(rejection.reason, RejectReason::Invalid);
    assert!(
        rejection.message.contains("/request/body/kind"),
        "{}",
        rejection.message
    );
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!((stats.rejected_invalid, stats.responses), (1, 1));
    assert!(stored_ids(&config.database_path, "s1").is_empty());
}

// Old producers: a batch without a request, on a connection that stays open, gets nothing back,
// and an invalid line without a request id is not answered either.
#[test]
fn a_batch_without_a_request_gets_nothing_back() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let server = start(&config);

    let mut stream = UnixStream::connect(&server.socket).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream.write_all(&line(event("s1", "plain", 1))).unwrap();
    stream.write_all(b"not json\n").unwrap();
    stream
        .write_all(br#"{"messages":[{"type":"session_event","kind":"nope"}]}"#)
        .unwrap();
    stream.write_all(b"\n").unwrap();
    let mut reader = BufReader::new(&stream);
    assert!(rest_after_close(&stream, &mut reader).is_empty());
    drop(stream);

    let (stats, _) = server.stop();
    assert_eq!(
        (stats.batches, stats.rejected_invalid, stats.responses),
        (1, 2, 0)
    );
    assert_eq!(stored_ids(&config.database_path, "s1"), ["plain"]);
}
