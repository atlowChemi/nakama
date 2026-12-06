//! Requests and responses (PRD 02 FR-9 and AC-7, spec question Q2): a request gets exactly one
//! response line on its connection, a producer that times out closes cleanly, requests are
//! validated like the rest of a batch, and old and new lines work with old and new readers.

mod common;

use std::io::{BufReader, Cursor, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::framing::{
    BatchReader, FrameError, ResponseError, decode_batch, decode_response, encode_batch,
    encode_response, read_response, request_header, write_batch, write_response,
};
use nakama_schema::limits::{MAX_LINE_BYTES, REJECTION_MESSAGE_CHARS};
use nakama_schema::{
    Batch, Decision, EventBody, Message, PermissionDecision, RejectReason, Rejection, Request,
    Response, ResponseBody, SCHEMA_VERSION, TurnFinished, ValidationError, response_schema,
    validate_batch,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The pre-request JSON Schema, as committed before requests existed: what an older app checks
/// every line against.
const SCHEMA_BEFORE_REQUESTS: &str = include_str!("fixtures/batch-before-requests.schema.json");

fn allow(request: &Request) -> Response {
    Response::to(
        request,
        ResponseBody::PermissionDecision(PermissionDecision {
            decision: Decision::Allow,
        }),
    )
}

fn request_of(batch: &Batch) -> &Request {
    batch.request.as_ref().expect("the batch carries a request")
}

/// Every response body the app can write.
fn responses(request: &Request) -> Vec<Response> {
    let mut responses: Vec<Response> = [
        Decision::Allow,
        Decision::Deny,
        Decision::Undecided,
        Decision::Answer {
            option: "Blue".to_owned(),
        },
        Decision::Other {
            text: "Teal, please".to_owned(),
        },
    ]
    .into_iter()
    .map(|decision| {
        Response::to(
            request,
            ResponseBody::PermissionDecision(PermissionDecision { decision }),
        )
    })
    .collect();
    for reason in [
        RejectReason::Invalid,
        RejectReason::Unsupported,
        RejectReason::Unavailable,
    ] {
        responses.push(Response::to(
            request,
            ResponseBody::Rejected(Rejection {
                reason,
                message: "why".to_owned(),
            }),
        ));
    }
    responses
}

// The wire shape, pinned: the request rides on the batch, tagged by `kind`.
#[test]
fn a_request_and_its_response_have_the_documented_shape() {
    let batch = common::permission_request("request-1");
    let json = serde_json::to_value(&batch).expect("serializes");
    assert_eq!(
        json["request"],
        json!({
            "schema_version": SCHEMA_VERSION,
            "id": "request-1",
            "timeout_ms": 20_000,
            "body": { "kind": "permission_decision", "event_id": "attention-1" },
        })
    );
    assert_eq!(json["messages"][0]["id"], "attention-1");

    let request = request_of(&batch);
    let shapes: Vec<Value> = responses(request)
        .iter()
        .map(|response| serde_json::to_value(response).expect("serializes"))
        .collect();
    assert_eq!(
        shapes[0],
        json!({
            "schema_version": SCHEMA_VERSION,
            "id": "request-1",
            "body": { "kind": "permission_decision", "decision": "allow" },
        })
    );
    assert_eq!(shapes[1]["body"]["decision"], "deny");
    assert_eq!(shapes[2]["body"]["decision"], "undecided");
    assert_eq!(
        shapes[3]["body"]["decision"],
        json!({ "answer": { "option": "Blue" } })
    );
    assert_eq!(
        shapes[4]["body"]["decision"],
        json!({ "other": { "text": "Teal, please" } })
    );
    assert_eq!(
        shapes[5]["body"],
        json!({ "kind": "rejected", "reason": "invalid", "message": "why" })
    );
    assert_eq!(shapes[6]["body"]["reason"], "unsupported");
    assert_eq!(shapes[7]["body"]["reason"], "unavailable");
}

#[test]
fn requests_and_responses_round_trip() {
    let batch = common::permission_request("request-1");
    let line = encode_batch(&batch).expect("encodes");
    assert_eq!(
        decode_batch(&line[..line.len() - 1]).expect("decodes"),
        batch
    );

    // A request may come with events of any kind, or with none.
    let mut every_kind = batch.clone();
    every_kind.messages = common::bodies()
        .into_iter()
        .enumerate()
        .map(|(index, body)| common::event(&format!("event-{index}"), body).into())
        .collect();
    let mut empty = batch.clone();
    empty.messages.clear();
    for batch in [every_kind, empty] {
        let line = encode_batch(&batch).expect("encodes");
        assert_eq!(
            decode_batch(&line[..line.len() - 1]).expect("decodes"),
            batch
        );
    }

    for response in responses(request_of(&batch)) {
        let line = encode_response(&response).expect("encodes");
        let (last, rest) = line.split_last().expect("not empty");
        assert_eq!(*last, b'\n');
        assert!(!rest.contains(&b'\n'), "one line");
        assert_eq!(decode_response(rest).expect("decodes"), response);
    }
}

/// The generated response schema accepts every response the app writes, and rejects an unknown
/// kind, like `decode_response`.
#[test]
fn the_response_schema_matches_what_serde_writes() {
    let validator = jsonschema::draft202012::new(&response_schema()).expect("a valid schema");
    let request = common::permission_request("request-1");
    for response in responses(request_of(&request)) {
        let value = serde_json::to_value(&response).expect("serializes");
        assert!(validator.is_valid(&value), "{value}");
    }
    let unknown = json!({ "schema_version": 1, "id": "r", "body": { "kind": "nope" } });
    assert!(!validator.is_valid(&unknown));
    assert!(matches!(
        decode_response(unknown.to_string().as_bytes()),
        Err(ResponseError::Invalid(_))
    ));
}

// AC-7: several batches on one connection read back as separate messages, and a request writes
// one response line that the client reads. Over a real Unix socket, both ends as the hook helper
// and the app use them.
#[test]
fn a_request_gets_exactly_one_response_line() {
    let (mut client, server) = UnixStream::pair().expect("a socket pair");
    let app = thread::spawn(move || {
        let mut writer = server.try_clone().expect("clones");
        let mut batches = Vec::new();
        let mut responses = 0;
        for batch in BatchReader::new(BufReader::new(server)) {
            let batch = batch.expect("a valid batch");
            if let Some(request) = &batch.request {
                write_response(&mut writer, &allow(request)).expect("writes");
                responses += 1;
            }
            batches.push(batch);
        }
        (batches, responses)
    });

    let plain: Vec<Batch> = (0..3)
        .map(|index| {
            common::event(
                &format!("plain-{index}"),
                EventBody::TurnFinished(TurnFinished::default()),
            )
            .into()
        })
        .collect();
    let request = common::permission_request("request-1");
    for batch in plain.iter().chain([&request]) {
        write_batch(&mut client, batch).expect("writes");
    }
    let mut reader = BufReader::new(client.try_clone().expect("clones"));
    let response = read_response(&mut reader).expect("one response");
    assert_eq!(response, allow(request_of(&request)));

    // Nothing follows the one line: once the app has read everything, the stream ends.
    client
        .shutdown(std::net::Shutdown::Write)
        .expect("shuts down");
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).expect("reads to the end");
    assert!(rest.is_empty(), "{:?}", String::from_utf8_lossy(&rest));

    let (batches, responses) = app.join().expect("app thread");
    assert_eq!(responses, 1);
    let mut sent = plain;
    sent.push(request);
    assert_eq!(batches, sent);
}

// A client that times out closes cleanly: it gets a timeout error, closes the connection, and the
// app sees the connection end rather than an error mid-line; its late answer fails to write
// instead of reaching anyone.
#[test]
fn a_client_that_times_out_closes_cleanly() {
    const TIMEOUT: Duration = Duration::from_millis(50);
    let (client, server) = UnixStream::pair().expect("a socket pair");
    let (read_request, answer_late) = std::sync::mpsc::channel::<()>();
    let app = thread::spawn(move || {
        let mut writer = server.try_clone().expect("clones");
        let mut batches = BatchReader::new(BufReader::new(server));
        let batch = batches.next().expect("a line").expect("a valid batch");
        read_request.send(()).expect("test still running");
        // The app is slow: the client gives up and closes first.
        let after_close = batches.next();
        assert!(after_close.is_none(), "the connection ended cleanly");
        let late = write_response(&mut writer, &allow(request_of(&batch)));
        late.expect_err("nobody reads a late answer")
    });

    let mut client = client;
    write_batch(&mut client, &common::permission_request("request-1")).expect("writes");
    client
        .set_read_timeout(Some(TIMEOUT))
        .expect("sets a timeout");
    let begun = Instant::now();
    let error = read_response(&mut BufReader::new(&client)).expect_err("no answer comes");
    assert!(error.is_timeout(), "{error}");
    assert!(begun.elapsed() >= TIMEOUT);
    assert!(
        error.to_string().starts_with("no response in time"),
        "{error}"
    );
    answer_late.recv().expect("the app read the request");
    drop(client);

    let late = app.join().expect("app thread");
    assert!(
        matches!(
            late.kind(),
            ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::NotConnected
        ),
        "{late}"
    );
}

#[test]
fn an_app_that_closes_without_answering_is_reported() {
    let mut reader = Cursor::new(b"\n\r\n".to_vec());
    assert!(matches!(
        read_response(&mut reader),
        Err(ResponseError::Closed)
    ));
}

// Schema validation applies to requests: the request is part of the batch's schema, so a bad
// request rejects the whole line with a precise path.
#[test]
fn requests_are_validated_with_the_batch() {
    let valid = serde_json::to_value(common::permission_request("request-1")).expect("json");
    let check = |edit: &dyn Fn(&mut Value)| {
        let mut line = valid.clone();
        edit(&mut line);
        validate_batch(line.to_string().as_bytes()).expect_err("rejected")
    };
    let violation = |error: ValidationError| match error {
        ValidationError::Schema(violations) => {
            let first = violations.into_iter().next().expect("one violation");
            (first.path, first.rule)
        }
        other => panic!("not a schema error: {other}"),
    };

    let unknown_kind = check(&|line| line["request"]["body"]["kind"] = "approve_all".into());
    assert_eq!(
        violation(unknown_kind),
        ("/request/body/kind".to_owned(), "const".to_owned())
    );

    let no_id = check(&|line| {
        line["request"]
            .as_object_mut()
            .expect("object")
            .remove("id");
    });
    assert_eq!(
        violation(no_id),
        ("/request".to_owned(), "required".to_owned())
    );

    let no_event = check(&|line| {
        line["request"]["body"]
            .as_object_mut()
            .expect("object")
            .remove("event_id");
    });
    assert_eq!(
        violation(no_event),
        ("/request/body".to_owned(), "required".to_owned())
    );

    let negative_timeout = check(&|line| line["request"]["timeout_ms"] = (-1).into());
    assert_eq!(
        violation(negative_timeout).0,
        "/request/timeout_ms".to_owned()
    );

    let newer = check(&|line| line["request"]["schema_version"] = (SCHEMA_VERSION + 1).into());
    assert!(
        matches!(
            &newer,
            ValidationError::UnsupportedVersion { path, version }
                if path == "/request/schema_version" && *version == u64::from(SCHEMA_VERSION + 1)
        ),
        "{newer}"
    );

    // A newer producer may add an optional field to a request, as anywhere else.
    let mut extra = valid.clone();
    extra["request"]["priority"] = "high".into();
    extra["request"]["body"]["note"] = "later".into();
    validate_batch(extra.to_string().as_bytes()).expect("unknown properties are allowed");
}

#[test]
fn an_invalid_request_still_names_its_id_and_version() {
    let mut line = serde_json::to_value(common::permission_request("request-7")).expect("json");
    line["request"]["body"]["kind"] = "approve_all".into();
    let bytes = line.to_string().into_bytes();
    assert!(matches!(decode_batch(&bytes), Err(FrameError::Invalid(_))));
    let header = request_header(&bytes).expect("a header");
    assert_eq!(header.id, "request-7");
    assert_eq!(header.schema_version, Some(u64::from(SCHEMA_VERSION)));
    assert_eq!(header.response_version(), SCHEMA_VERSION);

    let mut crlf = bytes.clone();
    crlf.extend_from_slice(b"\r");
    assert_eq!(request_header(&crlf), Some(header));

    // A version the app does not accept, or none, is answered in the app's own version.
    for version in [json!(SCHEMA_VERSION + 1), json!(0), json!("1"), Value::Null] {
        let mut line = line.clone();
        line["request"]["schema_version"] = version.clone();
        let header = request_header(line.to_string().as_bytes()).expect("a header");
        assert_eq!(header.response_version(), SCHEMA_VERSION, "{version}");
    }

    for unanswerable in [
        &b"not json"[..],
        br#"{"messages":[]}"#,
        br#"{"messages":[],"request":"r"}"#,
        br#"{"messages":[],"request":{"id":7}}"#,
        br#"[{"request":{"id":"r"}}]"#,
    ] {
        assert_eq!(
            request_header(unanswerable),
            None,
            "{}",
            String::from_utf8_lossy(unanswerable)
        );
    }
}

#[test]
fn responses_from_another_version_or_of_another_shape_are_rejected() {
    let request = common::permission_request("request-1");
    let mut newer = serde_json::to_value(allow(request_of(&request))).expect("json");
    newer["schema_version"] = (SCHEMA_VERSION + 1).into();
    // A newer app may also have a kind this producer does not know: the version is reported.
    newer["body"]["kind"] = "something_new".into();
    let error = decode_response(newer.to_string().as_bytes()).expect_err("rejected");
    assert!(
        matches!(error, ResponseError::UnsupportedVersion { version } if version == u64::from(SCHEMA_VERSION + 1)),
        "{error}"
    );

    let mut extra = serde_json::to_value(allow(request_of(&request))).expect("json");
    extra["body"]["note"] = "later".into();
    assert_eq!(
        decode_response(extra.to_string().as_bytes()).expect("unknown properties are allowed"),
        allow(request_of(&request))
    );

    for bad in [
        &b"not json"[..],
        br#"{"schema_version":1,"id":"r","body":{"kind":"permission_decision","decision":"maybe"}}"#,
        br#"{"schema_version":1,"body":{"kind":"rejected","reason":"invalid","message":""}}"#,
    ] {
        assert!(
            matches!(decode_response(bad), Err(ResponseError::Invalid(_))),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }

    let mut over = vec![b' '; MAX_LINE_BYTES + 1];
    over.push(b'\n');
    assert!(matches!(
        read_response(&mut Cursor::new(over)),
        Err(ResponseError::LineTooLong { .. })
    ));
}

/// The batch as an app from before requests deserializes it: its messages only, unknown
/// properties ignored.
#[derive(Debug, Deserialize)]
struct BatchBeforeRequests {
    messages: Vec<Message>,
}

// Old producer, new app: a line from a helper that predates requests decodes unchanged, with no
// request, so the app writes nothing back; and a new producer's plain batch is byte-for-byte the
// line it always was.
#[test]
fn an_old_batch_reads_as_a_batch_without_a_request() {
    let event = common::event("old-1", EventBody::TurnFinished(TurnFinished::default()));
    let event_json = serde_json::to_string(&event).expect("json");
    let old_line = format!(
        r#"{{"messages":[{{"type":"session_event",{}]}}"#,
        &event_json[1..]
    );

    let batch = decode_batch(old_line.as_bytes()).expect("an old line is still valid");
    assert_eq!(batch.request, None);
    assert_eq!(batch, Batch::from(event));
    let new_line = encode_batch(&batch).expect("encodes");
    assert_eq!(&new_line[..new_line.len() - 1], old_line.as_bytes());
}

// New producer, old app: a request's line still passes the old app's checks (unknown properties
// are allowed), so the old app stores its events; it just never answers, which the producer's
// timeout covers.
#[test]
fn a_request_line_is_a_valid_batch_to_an_app_from_before_requests() {
    let old_schema: Value = serde_json::from_str(SCHEMA_BEFORE_REQUESTS).expect("the old schema");
    assert!(
        old_schema["properties"].get("request").is_none(),
        "the fixture predates requests"
    );
    let old_validator = jsonschema::draft202012::new(&old_schema).expect("a valid schema");

    let batch = common::permission_request("request-1");
    let line = encode_batch(&batch).expect("encodes");
    let value: Value = serde_json::from_slice(&line).expect("json");
    let errors: Vec<String> = old_validator
        .iter_errors(&value)
        .map(|error| error.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");

    let old: BatchBeforeRequests = serde_json::from_slice(&line).expect("the old app reads it");
    assert_eq!(old.messages, batch.messages);
}

#[test]
fn a_long_rejection_message_is_cut_by_its_limit() {
    let cut = nakama_schema::limits::truncate_chars(&"x".repeat(5_000), REJECTION_MESSAGE_CHARS);
    assert_eq!(cut.chars().count(), REJECTION_MESSAGE_CHARS);
}

/// A request whose producer waits with a deadline: the reader returns as soon as the line
/// arrives, not at the deadline.
#[test]
fn an_answer_before_the_timeout_returns_at_once() {
    let (mut client, mut server) = UnixStream::pair().expect("a socket pair");
    let request = common::permission_request("request-1");
    let response = allow(request_of(&request));
    let sent = response.clone();
    let app = thread::spawn(move || {
        let mut reader = BatchReader::new(BufReader::new(server.try_clone().expect("clones")));
        reader.next().expect("a line").expect("a valid batch");
        write_response(&mut server, &sent).expect("writes");
        server.flush().expect("flushes");
    });
    write_batch(&mut client, &request).expect("writes");
    client
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("sets a timeout");
    let begun = Instant::now();
    assert_eq!(
        read_response(&mut BufReader::new(&client)).expect("answered"),
        response
    );
    assert!(begun.elapsed() < Duration::from_secs(30));
    app.join().expect("app thread");
}

/// "Other": one rule for blank words, the same as the webview's (`\s` with U+0085).
#[test]
fn blank_words_are_white_space_as_javascript_and_rust_both_see_it() {
    for blank in [
        "",
        " ",
        "\t\n\r",
        "\u{85}",
        "\u{feff}",
        "\u{a0}\u{2028}\u{3000}",
        "\u{b}\u{c}",
    ] {
        assert!(nakama_schema::request::is_blank(blank), "{blank:?}");
    }
    for words in ["a", " a ", "\u{200b}", "\u{85}x"] {
        assert!(!nakama_schema::request::is_blank(words), "{words:?}");
    }
}
