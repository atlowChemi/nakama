//! Newline-delimited framing: several batches on one stream read back as separate batches
//! (PRD 02 AC-7, one-way part).

mod common;

use std::io::{BufReader, Cursor};

use nakama_schema::framing::{BatchReader, FrameError, decode_batch, encode_batch, write_batch};
use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, Batch, EventBody, Plan, PlanStep,
    PlanStepStatus, QuestionOrigin, SessionUpdated, TurnFinished, TurnStarted,
};

fn batches() -> Vec<Batch> {
    let mut batches: Vec<Batch> = common::bodies()
        .into_iter()
        .enumerate()
        .map(|(index, body)| common::event(&format!("event-{index}"), body).into())
        .collect();
    // One batch with several messages, and one whose text contains newlines.
    batches.push(Batch::new(vec![
        common::event(
            "multi-1",
            EventBody::TurnStarted(TurnStarted {
                prompt_preview: Some("line one\nline two\r\n".to_owned()),
                ..TurnStarted::default()
            }),
        )
        .into(),
        common::event("multi-2", EventBody::TurnFinished(TurnFinished::default())).into(),
    ]));
    batches
}

#[test]
fn several_batches_on_one_stream_read_back_separately() {
    let sent = batches();
    let mut stream = Vec::new();
    for batch in &sent {
        write_batch(&mut stream, batch).expect("writes");
    }
    assert_eq!(
        stream.split(|&byte| byte == b'\n').count() - 1,
        sent.len(),
        "exactly one newline per batch"
    );

    // A tiny buffer makes lines span several reads.
    let reader = BatchReader::new(BufReader::with_capacity(7, Cursor::new(stream)));
    let received: Vec<Batch> = reader
        .collect::<Result<_, _>>()
        .expect("every line is a batch");
    assert_eq!(received, sent);
}

#[test]
fn encoded_batch_is_one_line() {
    for batch in batches() {
        let line = encode_batch(&batch).expect("encodes");
        let (last, rest) = line.split_last().expect("not empty");
        assert_eq!(*last, b'\n');
        assert!(!rest.contains(&b'\n'));
        assert_eq!(decode_batch(rest).expect("decodes"), batch);
    }
}

#[test]
fn blank_lines_crlf_and_a_missing_final_newline_are_accepted() {
    let sent = batches();
    let mut stream = b"\n  \r\n".to_vec();
    for batch in &sent {
        let mut line = encode_batch(batch).expect("encodes");
        line.pop();
        line.extend_from_slice(b"\r\n\n");
        stream.extend_from_slice(&line);
    }
    stream.pop();
    stream.pop();

    let received: Vec<Batch> = BatchReader::new(Cursor::new(stream))
        .collect::<Result<_, _>>()
        .expect("every line is a batch");
    assert_eq!(received, sent);
}

#[test]
fn a_bad_line_is_reported_and_later_lines_still_read() {
    let sent = batches();
    let mut stream = encode_batch(&sent[0]).expect("encodes");
    stream.extend_from_slice(b"{\"messages\": [nope]}\n");
    stream.extend_from_slice(&encode_batch(&sent[1]).expect("encodes"));

    let results: Vec<_> = BatchReader::new(Cursor::new(stream)).collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].as_ref().expect("first is fine"), &sent[0]);
    assert!(matches!(results[1], Err(FrameError::Invalid(_))));
    assert_eq!(results[2].as_ref().expect("third is fine"), &sent[1]);
}

#[test]
fn an_oversized_line_is_rejected_without_parsing_and_skipped() {
    let sent = batches();
    let small = encode_batch(&sent[0]).expect("encodes");
    let limit = small.len() - 1;

    let mut stream = small.clone();
    stream.extend_from_slice(&vec![b'x'; limit * 3]);
    stream.push(b'\n');
    stream.extend_from_slice(&small);

    let reader =
        BatchReader::with_max_line_bytes(BufReader::with_capacity(5, Cursor::new(stream)), limit);
    let results: Vec<_> = reader.collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].as_ref().expect("first is fine"), &sent[0]);
    assert!(matches!(results[1], Err(FrameError::LineTooLong { limit: l }) if l == limit));
    assert_eq!(results[2].as_ref().expect("third is fine"), &sent[0]);
}

#[test]
fn a_line_one_byte_over_the_limit_is_rejected() {
    let line = encode_batch(&batches()[0]).expect("encodes");
    let limit = line.len() - 2; // the JSON is one byte longer than the limit

    let mut reader = BatchReader::with_max_line_bytes(Cursor::new(line.clone()), limit);
    assert!(matches!(
        reader.read_batch(),
        Err(FrameError::LineTooLong { .. })
    ));
    assert!(reader.read_batch().expect("reads").is_none());

    let mut reader = BatchReader::with_max_line_bytes(Cursor::new(line), limit + 1);
    assert!(reader.read_batch().expect("reads").is_some());
}

#[test]
fn an_empty_stream_has_no_batches() {
    assert_eq!(BatchReader::new(Cursor::new(Vec::new())).count(), 0);
}

#[test]
fn long_fields_and_large_batches_are_accepted() {
    // Nothing is rejected for length (spec question Q30): a long question with many options, a
    // big plan and a batch of many messages all read back unchanged with the default line cap.
    let long = "word ".repeat(2_000);
    let question = common::event(
        "long-question",
        EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: None,
            request: AttentionRequest::Question {
                origin: QuestionOrigin::AskUserQuestion,
                question: long.clone(),
                options: (0..200)
                    .map(|index| AttentionOption {
                        label: format!("Option {index}: {long}"),
                        description: Some(long.clone()),
                    })
                    .collect(),
                multi_select: true,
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
            title: Some(long.clone()),
            plan: Some(Plan {
                steps: (0..500)
                    .map(|index| PlanStep {
                        content: format!("Step {index}: {long}"),
                        status: PlanStepStatus::Pending,
                    })
                    .collect(),
            }),
            ..SessionUpdated::default()
        }),
    );
    let many: Batch = Batch::new(
        (0..5_000)
            .map(|index| {
                common::event(
                    &format!("many-{index}"),
                    EventBody::TurnFinished(TurnFinished::default()),
                )
                .into()
            })
            .collect(),
    );
    let sent = vec![Batch::from(question), Batch::from(plan), many];

    let mut stream = Vec::new();
    for batch in &sent {
        write_batch(&mut stream, batch).expect("writes");
    }
    assert!(stream.len() > 1024 * 1024, "well past the old 1 MiB cap");

    let received: Vec<Batch> = BatchReader::new(Cursor::new(stream))
        .collect::<Result<_, _>>()
        .expect("long fields are accepted");
    assert_eq!(received, sent);
}
