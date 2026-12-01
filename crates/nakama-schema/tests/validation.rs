//! Schema generation and validation (PRD 02 FR-5, FR-6, FR-10; AC-2, AC-3 and AC-6).

mod common;

use std::io::Cursor;
use std::time::{Duration, Instant};

use nakama_schema::framing::{BatchReader, FrameError, decode_batch, encode_batch};
use nakama_schema::limits::MAX_LINE_BYTES;
use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, Batch, EventBody,
    MAX_DISPLAYED_VIOLATIONS, Plan, PlanStep, PlanStepStatus, QuestionOrigin, SCHEMA_VERSION,
    SessionUpdated, ValidationError, Violation, batch_schema, validate_batch,
};
use serde_json::{Value, json};

/// A batch with one event of every kind, as JSON.
fn every_kind() -> Batch {
    Batch::new(
        common::bodies()
            .into_iter()
            .enumerate()
            .map(|(index, body)| common::event(&format!("event-{index}"), body).into())
            .collect(),
    )
}

/// One `turn.started` event, as a JSON value to break.
fn one_event() -> Value {
    serde_json::to_value(every_kind().messages[3].clone()).expect("serializes")
}

fn batch_of(messages: &[Value]) -> Vec<u8> {
    serde_json::to_vec(&json!({ "messages": messages })).expect("serializes")
}

/// The schema violations for `bytes`, failing the test if it is rejected some other way.
fn violations(bytes: &[u8]) -> Vec<Violation> {
    match validate_batch(bytes) {
        Err(ValidationError::Schema(violations)) => violations,
        other => panic!("expected schema violations, got {other:?}"),
    }
}

fn assert_single(violations: &[Violation], path: &str, rule: &str, mentions: &[&str]) {
    let [violation] = violations else {
        panic!("expected one violation, got {violations:#?}");
    };
    assert_eq!(violation.path, path, "{violation:?}");
    assert_eq!(violation.rule, rule, "{violation:?}");
    for text in mentions {
        assert!(
            violation.message.contains(text),
            "{violation:?} should mention {text}"
        );
    }
}

#[test]
fn a_valid_batch_passes() {
    let batch = every_kind();
    let bytes = serde_json::to_vec(&batch).expect("serializes");
    assert_eq!(validate_batch(&bytes).expect("valid"), batch);
}

#[test]
fn minimal_events_pass() {
    let minimal = json!({
        "type": "session_event",
        "schema_version": SCHEMA_VERSION,
        "id": "event-1",
        "timestamp_us": 1,
        "session": { "source": "opencode", "id": "session-1" },
        "tool": { "kind": "unknown" },
        "body": { "kind": "attention.resolved" }
    });
    validate_batch(&batch_of(&[minimal])).expect("only required fields");
    validate_batch(br#"{"messages":[]}"#).expect("an empty batch is structurally fine");
}

#[test]
fn an_unknown_kind_is_rejected_at_the_kind() {
    let mut event = one_event();
    event["body"]["kind"] = json!("turn.exploded");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/body/kind",
        "const",
        &["\"turn.exploded\"", "\"turn.started\"", "\"session.ended\""],
    );
}

#[test]
fn an_unknown_tag_elsewhere_is_rejected_at_its_tag() {
    let mut event = one_event();
    event["tool"]["kind"] = json!("mystery");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/tool/kind",
        "const",
        &["\"mystery\"", "\"claude_code\""],
    );

    let mut event = one_event();
    event["type"] = json!("usage_snapshot");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/type",
        "const",
        &["\"usage_snapshot\"", "\"session_event\""],
    );

    let mut event = one_event();
    event["session"]["source"] = json!("cursor");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/session/source",
        "const",
        &["\"cursor\"", "\"claude-code\"", "\"opencode\""],
    );
}

#[test]
fn a_missing_envelope_field_is_rejected_by_name() {
    for field in [
        "schema_version",
        "id",
        "timestamp_us",
        "session",
        "tool",
        "body",
    ] {
        let mut event = one_event();
        event.as_object_mut().expect("object").remove(field);
        assert_single(
            &violations(&batch_of(&[event])),
            "/messages/0",
            "required",
            &[&format!("\"{field}\"")],
        );
    }
}

#[test]
fn a_missing_kind_is_rejected_by_name() {
    let mut event = one_event();
    event["body"]
        .as_object_mut()
        .expect("object")
        .remove("kind");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/body",
        "required",
        &["\"kind\""],
    );
}

#[test]
fn a_bad_body_field_is_rejected_inside_the_body() {
    let mut event = one_event();
    event["body"] = json!({ "kind": "tool.started", "summary": "cargo test" });
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/body",
        "required",
        &["\"tool_name\""],
    );

    let mut event = one_event();
    event["body"] = json!({
        "kind": "session.updated",
        "plan": { "steps": [
            { "content": "Read", "status": "completed" },
            { "content": "Write", "status": "maybe" }
        ] }
    });
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/body/plan/steps/1/status",
        "const",
        &["\"maybe\"", "\"in_progress\""],
    );
}

#[test]
fn a_wrong_type_is_rejected_at_the_field() {
    let mut event = one_event();
    event["id"] = json!(7);
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/id",
        "type",
        &["\"string\""],
    );

    let mut event = one_event();
    event["parent_session"] = json!("session-0");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/parent_session",
        "type",
        &["\"object\"", "\"null\""],
    );

    let mut event = one_event();
    event["parent_session"] = json!({ "source": "claude-code" });
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/parent_session",
        "required",
        &["\"id\""],
    );
}

#[test]
fn every_violation_in_a_batch_is_reported() {
    let mut first = one_event();
    first.as_object_mut().expect("object").remove("id");
    let mut second = one_event();
    second["body"]["kind"] = json!("nope");
    let found = violations(&batch_of(&[first, second]));
    let paths: Vec<&str> = found.iter().map(|v| v.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/messages/0", "/messages/1/body/kind"],
        "{found:#?}"
    );
}

#[test]
fn unsupported_versions_are_rejected_before_the_schema() {
    for version in [0, u64::from(SCHEMA_VERSION) + 1, u64::from(u32::MAX) + 1] {
        let mut event = one_event();
        event["schema_version"] = json!(version);
        // A newer producer's unknown kind must not hide its version.
        event["body"]["kind"] = json!("from.the.future");
        let error = validate_batch(&batch_of(&[one_event(), event])).expect_err("rejected");
        let ValidationError::UnsupportedVersion { path, version: got } = &error else {
            panic!("expected an unsupported version, got {error:?}");
        };
        assert_eq!(path, "/messages/1/schema_version");
        assert_eq!(*got, version);
        let text = error.to_string();
        assert!(text.contains("/messages/1/schema_version"), "{text}");
        assert!(
            text.contains(&format!("accepts version {SCHEMA_VERSION}")),
            "{text}"
        );
    }
}

#[test]
fn the_current_version_is_accepted() {
    // With only version 1, there is no previous version: 1 is accepted, 0 and 2 are not.
    assert_eq!(SCHEMA_VERSION, 1);
    assert!(nakama_schema::is_supported_schema_version(1));
    assert!(!nakama_schema::is_supported_schema_version(0));
    assert!(!nakama_schema::is_supported_schema_version(2));
    let mut event = one_event();
    event["schema_version"] = json!(1);
    validate_batch(&batch_of(&[event])).expect("version 1");
}

#[test]
fn a_non_integer_version_is_a_schema_violation() {
    let mut event = one_event();
    event["schema_version"] = json!("1");
    assert_single(
        &violations(&batch_of(&[event])),
        "/messages/0/schema_version",
        "type",
        &["\"integer\""],
    );
}

#[test]
fn other_rejections() {
    assert!(matches!(
        validate_batch(b"{\"messages\": [nope]}"),
        Err(ValidationError::Json(_))
    ));
    assert_single(&violations(b"[]"), "", "type", &["\"object\""]);
    assert_single(&violations(b"{}"), "", "required", &["\"messages\""]);

    // Structure matches, but the number does not fit the field: serde still rejects it.
    let mut event = one_event();
    event["pid"] = json!(u64::from(u32::MAX) + 1);
    assert!(matches!(
        validate_batch(&batch_of(&[event])),
        Err(ValidationError::Deserialize(_))
    ));
}

#[test]
fn errors_name_the_path_and_the_rule() {
    let mut event = one_event();
    event["body"]["kind"] = json!("turn.exploded");
    let text = validate_batch(&batch_of(&[event]))
        .expect_err("rejected")
        .to_string();
    assert!(text.contains("/messages/0/body/kind"), "{text}");
    assert!(text.contains("(const)"), "{text}");
}

#[test]
fn long_fields_validate() {
    // Spec question Q30: nothing is rejected for length.
    let long = "a long question, ".repeat(10_000);
    let question = common::event(
        "long-question",
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: Some("tool-1".to_owned()),
            request: AttentionRequest::Question {
                origin: QuestionOrigin::EndOfTurn,
                question: long.clone(),
                options: (0..1_000)
                    .map(|index| AttentionOption {
                        label: format!("Option {index}"),
                        description: Some(long[..2_000].to_owned()),
                    })
                    .collect(),
                multi_select: false,
            },
            prompt_id: None,
            agent_id: None,
            input_digest: None,
            mcp_server: None,
            reminder: false,
        }),
    );
    let plan = common::event(
        "big-plan",
        EventBody::SessionUpdated(SessionUpdated {
            plan: Some(Plan {
                steps: (0..10_000)
                    .map(|index| PlanStep {
                        content: format!("Step {index}: {}", &long[..500]),
                        status: PlanStepStatus::InProgress,
                    })
                    .collect(),
            }),
            ..SessionUpdated::default()
        }),
    );
    let batch = Batch::new(vec![question.into(), plan.into()]);
    let line = encode_batch(&batch).expect("encodes");
    assert!(line.len() > 4 * 1024 * 1024, "a large line: {}", line.len());
    assert_eq!(validate_batch(&line).expect("long fields validate"), batch);
}

#[test]
fn an_over_cap_line_is_still_rejected_by_framing() {
    // Valid JSON, one byte over the cap: rejected for its size before it is validated.
    let filler = "x".repeat(MAX_LINE_BYTES);
    let line = serde_json::to_vec(&json!({ "messages": [], "filler": filler })).expect("encodes");
    assert!(line.len() > MAX_LINE_BYTES);
    assert!(matches!(
        decode_batch(&line),
        Err(FrameError::LineTooLong { limit }) if limit == MAX_LINE_BYTES
    ));
    let mut stream = line;
    stream.push(b'\n');
    let results: Vec<_> = BatchReader::new(Cursor::new(stream)).collect();
    assert!(matches!(
        results.as_slice(),
        [Err(FrameError::LineTooLong { .. })]
    ));
}

#[test]
fn framing_validates_each_line() {
    let mut event = one_event();
    event["body"]["kind"] = json!("turn.exploded");
    let error = decode_batch(&batch_of(&[event])).expect_err("rejected");
    assert!(matches!(
        error,
        FrameError::Invalid(ValidationError::Schema(_))
    ));
}

#[test]
fn validating_a_typical_batch_is_fast() {
    // PRD 02 AC-6: a typical batch (10 events) validates in well under 1 ms. The threshold is
    // generous, to catch regressions rather than tune. CI runs `cargo test` in debug only, so CI
    // checks AC-6 at the debug threshold (5 ms); the 1 ms release threshold is checked locally
    // with `cargo test --release -p nakama-schema`.
    let line = encode_batch(&every_kind()).expect("encodes");
    assert_eq!(every_kind().messages.len(), 10);
    validate_batch(&line).expect("valid"); // compiles the validator once

    let runs = 200;
    let start = Instant::now();
    for _ in 0..runs {
        validate_batch(&line).expect("valid");
    }
    let average = start.elapsed() / runs;
    let threshold = if cfg!(debug_assertions) {
        Duration::from_millis(5)
    } else {
        Duration::from_millis(1)
    };
    assert!(
        average < threshold,
        "validating 10 events took {average:?} on average"
    );
}

#[test]
fn the_schema_has_no_size_limits() {
    // Spec question Q30: structure only.
    fn walk(value: &Value, path: &str) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    assert!(
                        ![
                            "maxLength",
                            "minLength",
                            "maxItems",
                            "minItems",
                            "maxProperties",
                            "minProperties",
                            "maxContains",
                            "maximum",
                            "exclusiveMaximum",
                        ]
                        .contains(&key.as_str()),
                        "{path}/{key} is a size limit"
                    );
                    walk(child, &format!("{path}/{key}"));
                }
            }
            Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    walk(child, &format!("{path}/{index}"));
                }
            }
            _ => {}
        }
    }
    walk(&batch_schema(), "");
}

#[test]
fn the_schema_covers_every_wire_type_and_nests_the_body() {
    let schema = batch_schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["required"], json!(["messages"]));

    let defs = schema["$defs"].as_object().expect("$defs");
    for name in [
        "Message",
        "SessionEvent",
        "SessionKey",
        "Source",
        "ReportingTool",
        "Timestamp",
        "EventBody",
        "SessionStarted",
        "SessionUpdated",
        "Plan",
        "PlanStep",
        "PlanStepStatus",
        "SubagentActivity",
        "SubagentState",
        "SessionEnded",
        "TurnStarted",
        "ToolStarted",
        "ToolFinished",
        "ToolOutcome",
        "ChildSession",
        "AttentionRequested",
        "AttentionRequest",
        "QuestionOrigin",
        "AttentionOption",
        "AttentionResolved",
        "TurnFinished",
        "TurnFailed",
    ] {
        assert!(defs.contains_key(name), "$defs is missing {name}");
    }

    let event = &defs["SessionEvent"];
    assert_eq!(event["properties"]["body"]["$ref"], "#/$defs/EventBody");
    let required = event["required"].as_array().expect("required");
    for field in [
        "schema_version",
        "id",
        "timestamp_us",
        "session",
        "tool",
        "body",
    ] {
        assert!(required.contains(&json!(field)), "{field} is required");
    }

    let kinds: Vec<&str> = defs["EventBody"]["oneOf"]
        .as_array()
        .expect("body is a oneOf")
        .iter()
        .map(|branch| {
            assert_eq!(branch["required"], json!(["kind"]));
            branch["properties"]["kind"]["const"]
                .as_str()
                .expect("each branch is tagged by kind")
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "session.started",
            "session.updated",
            "session.ended",
            "turn.started",
            "tool.started",
            "tool.finished",
            "attention.requested",
            "attention.resolved",
            "turn.finished",
            "turn.failed",
        ]
    );
    let bodies: Vec<&str> = common::bodies().iter().map(EventBody::kind).collect();
    assert_eq!(kinds, bodies, "the schema and the Rust enum agree");
}

#[test]
fn a_float_version_counts_as_an_integer() {
    let mut event = one_event();
    event["schema_version"] = json!(2.0);
    assert!(matches!(
        validate_batch(&batch_of(&[event])),
        Err(ValidationError::UnsupportedVersion { version: 2, .. })
    ));
}

#[test]
fn a_duplicate_key_is_rejected() {
    // The parsed value would keep the last `kind`; serde on the raw bytes rejects the duplicate.
    let event = serde_json::to_string(&one_event()).expect("serializes");
    let duplicated = event.replacen(
        "\"kind\":\"turn.started\"",
        "\"kind\":\"tool.started\",\"kind\":\"turn.started\"",
        1,
    );
    assert_ne!(duplicated, event);
    let line = format!("{{\"messages\":[{duplicated}]}}");
    assert!(matches!(
        validate_batch(line.as_bytes()),
        Err(ValidationError::Deserialize(_))
    ));
}

#[test]
fn many_violations_are_all_kept_and_briefly_displayed() {
    // Thousands of bad values are reported in linear time; the message lists the first few.
    let count = 10_000;
    let mut event = one_event();
    event["body"] = json!({
        "kind": "session.updated",
        "plan": { "steps": vec![json!({ "content": "Step", "status": "maybe" }); count] }
    });
    let line = batch_of(&[event]);
    let start = Instant::now();
    let error = validate_batch(&line).expect_err("rejected");
    let elapsed = start.elapsed();
    let ValidationError::Schema(found) = &error else {
        panic!("expected schema violations, got {error:?}");
    };
    assert_eq!(found.len(), count);
    assert_eq!(
        found[count - 1].path,
        format!("/messages/0/body/plan/steps/{}/status", count - 1)
    );
    let text = error.to_string();
    assert_eq!(text.matches("(const)").count(), MAX_DISPLAYED_VIOLATIONS);
    assert!(
        text.ends_with(&format!("; and {} more", count - MAX_DISPLAYED_VIOLATIONS)),
        "{text}"
    );
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}
