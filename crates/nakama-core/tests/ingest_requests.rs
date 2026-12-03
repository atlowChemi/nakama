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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use nakama_core::ingest::{IngestServer, ResponseFuture};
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

/// Set when the future it is in is dropped.
struct DroppedFlag(Arc<AtomicBool>);

impl Drop for DroppedFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A responder that never answers: it tells `asked` it was asked, and sets `dropped` when its
/// future is dropped.
fn never_answering(
    asked: mpsc::Sender<()>,
    dropped: Arc<AtomicBool>,
) -> impl Fn(Request, Vec<Message>) -> ResponseFuture + Send + Sync {
    let asked = Mutex::new(asked);
    move |_, _| {
        let flag = DroppedFlag(Arc::clone(&dropped));
        asked.lock().expect("asked").send(()).expect("test running");
        Box::pin(async move {
            let _flag = flag;
            std::future::pending::<ResponseBody>().await
        })
    }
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

// A producer that times out closes cleanly: it closes the connection, the server drops the
// request's future (the responder's signal that nobody waits any more), writes nothing, and the
// batch stays stored.
#[test]
fn a_producer_that_hangs_up_drops_its_request() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (asked, was_asked) = mpsc::channel();
    let dropped = Arc::new(AtomicBool::new(false));
    let server = IngestServer::bind(&config)
        .expect("bind")
        .with_responder(never_answering(asked, Arc::clone(&dropped)));
    let server = start_server(server, &config, |_| {});

    let stream = send_request(
        &server.socket,
        &permission_request("s1", "request-1", PATIENCE),
    );
    was_asked
        .recv_timeout(PATIENCE)
        .expect("the responder was asked");
    assert!(!dropped.load(Ordering::SeqCst));
    // The producer's own timeout passes: it gives up and closes.
    stream
        .set_read_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let error = read_response(&mut BufReader::new(&stream)).expect_err("no answer");
    assert!(error.is_timeout(), "{error}");
    drop(stream);

    let (stats, _) = server.stop();
    assert!(dropped.load(Ordering::SeqCst), "the request was dropped");
    assert_eq!((stats.responses, stats.requests_dropped), (0, 1));
    assert_eq!(stored_ids(&config.database_path, "s1"), ["attention"]);
}

// When the request's own timeout passes first, the server drops it and writes nothing, and the
// connection reads on.
#[test]
fn a_request_past_its_timeout_is_dropped_unanswered() {
    let dir = TempDir::new().unwrap();
    let config = config(dir.path());
    let (asked, was_asked) = mpsc::channel();
    let dropped = Arc::new(AtomicBool::new(false));
    let server = IngestServer::bind(&config)
        .expect("bind")
        .with_responder(never_answering(asked, Arc::clone(&dropped)));
    let server = start_server(server, &config, |_| {});

    let stream = send_request(
        &server.socket,
        &permission_request("s1", "request-1", Duration::from_millis(1)),
    );
    was_asked
        .recv_timeout(PATIENCE)
        .expect("the responder was asked");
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
    assert!(dropped.load(Ordering::SeqCst), "the request was dropped");
    assert_eq!((stats.responses, stats.requests_dropped), (0, 1));
    assert_eq!(
        stored_ids(&config.database_path, "s1"),
        ["attention", "later"]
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
