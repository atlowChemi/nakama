//! PRD 08 AC-6: no transcript content reaches the database after a conversation is opened.

use std::fs;
use std::path::Path;

use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionKey, SessionStarted, Source,
    Timestamp, TurnFinished, TurnStarted,
};

use super::CLI;
use crate::store::Store;
use crate::transcript::{Conversation, EventBody as TranscriptEvent, TranscriptSource};

/// Text found only in the fixture transcript: its prompt, a tool's output and Claude's reply.
const MARKERS: [&str; 3] = ["MARKER-PROMPT", "MARKER-OUTPUT", "MARKER-REPLY"];

fn event(id: &str, micros: u64, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: SessionKey {
            source: Source::ClaudeCode,
            id: "s1".to_owned(),
        },
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/work/example".to_owned()),
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

/// Every byte of every file in `dir`: the database and its journal files.
fn contents(dir: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            all.extend(fs::read(&path).unwrap());
        }
    }
    all
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn opening_a_conversation_writes_no_transcript_text_to_the_database() {
    let transcripts = tempfile::tempdir().unwrap();
    let path = transcripts.path().join("s1.jsonl");
    fs::write(&path, CLI).unwrap();
    let data = tempfile::tempdir().unwrap();
    let database = data.path().join("nakama.sqlite");
    let mut store = Store::open(&database).unwrap();
    store
        .append(&event(
            "e1",
            1_000,
            EventBody::SessionStarted(SessionStarted {
                transcript_path: Some(path.to_string_lossy().into_owned()),
                ..SessionStarted::default()
            }),
        ))
        .unwrap();

    let session = store
        .session(&SessionKey {
            source: Source::ClaudeCode,
            id: "s1".to_owned(),
        })
        .unwrap()
        .unwrap();
    let transcript = session.base().transcript_path.expect("the stored path");
    let mut conversation = Conversation::open(
        &TranscriptSource::Session {
            path: transcript.into(),
        },
        None,
    );
    let events = conversation.poll();
    let shown = serde_json::to_string(&conversation.items()).unwrap();
    for marker in MARKERS {
        assert!(shown.contains(marker), "the view has {marker}");
    }
    assert!(matches!(
        events.last(),
        Some(TranscriptEvent::Loaded { .. })
    ));

    // The session goes on while the conversation is open.
    store
        .append(&event(
            "e2",
            2_000,
            EventBody::TurnStarted(TurnStarted::default()),
        ))
        .unwrap();
    store
        .append(&event(
            "e3",
            3_000,
            EventBody::TurnFinished(TurnFinished::default()),
        ))
        .unwrap();
    drop(conversation);
    drop(store);

    let bytes = contents(data.path());
    assert!(!bytes.is_empty());
    assert!(contains(&bytes, "s1.jsonl"), "the scan reads the database");
    for marker in MARKERS {
        assert!(!contains(&bytes, marker), "{marker} reached the database");
    }
}
