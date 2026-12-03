use std::path::Path;
use std::sync::Mutex;

use nakama_core::store::Store;
use nakama_schema::{
    EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionStarted, Source, Timestamp,
};
use tauri::Manager;
use tauri::test::{MockRuntime, mock_app};
use tempfile::TempDir;

use super::*;

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

/// Session `id` started, reporting `transcript` as its transcript path.
fn started(id: &str, transcript: Option<&str>) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!("start-{id}"),
        timestamp: Timestamp::from_micros(1_000_000),
        session: key(id),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/work/project".to_owned()),
        project_dir: Some("/work/project".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body: EventBody::SessionStarted(SessionStarted {
            transcript_path: transcript.map(str::to_owned),
            ..SessionStarted::default()
        }),
    }
}

/// An app with a store holding `events` at `dir`, and a Finder that records what it was asked to
/// select and answers with `answer`.
fn app_with(
    dir: &Path,
    events: &[SessionEvent],
    answer: Result<(), String>,
) -> (tauri::App<MockRuntime>, Arc<Mutex<Vec<PathBuf>>>) {
    let path = dir.join("nakama.db");
    Store::open(&path).unwrap().append_all(events).unwrap();
    let app = mock_app();
    app.manage(SessionReader::open(&path, Arc::default()));
    let selected = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&selected);
    app.manage(Finder::new(move |path| {
        recorded.lock().unwrap().push(path);
        answer.clone()
    }));
    (app, selected)
}

fn reveal(app: &tauri::App<MockRuntime>, id: &str) -> Result<(), RevealError> {
    async_runtime::block_on(reveal_transcript(app.state(), app.state(), key(id)))
}

#[test]
fn reveals_the_transcript_the_session_reported() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("session.jsonl");
    std::fs::write(&transcript, "{}\n").unwrap();
    let (app, selected) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
        Ok(()),
    );

    assert_eq!(reveal(&app, "s1"), Ok(()));
    assert_eq!(*selected.lock().unwrap(), vec![transcript]);
}

#[test]
fn says_why_when_there_is_nothing_to_reveal() {
    let dir = TempDir::new().unwrap();
    let gone = dir.path().join("gone.jsonl");
    // Files that are there, but no transcript, or not named straight.
    let notes = dir.path().join("notes.txt");
    std::fs::write(&notes, "").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("session.jsonl"), "{}\n").unwrap();
    let around = dir.path().join("sub").join("..").join("session.jsonl");
    // A folder is not a transcript file, whatever its name.
    let folder = dir.path().join("folder.jsonl");
    std::fs::create_dir(&folder).unwrap();
    let (app, selected) = app_with(
        dir.path(),
        &[
            started("none", None),
            started("relative", Some("projects/session.jsonl")),
            started("gone", Some(gone.to_str().unwrap())),
            started("notes", Some(notes.to_str().unwrap())),
            started("around", Some(around.to_str().unwrap())),
            started("folder", Some(folder.to_str().unwrap())),
        ],
        Ok(()),
    );

    assert_eq!(reveal(&app, "unknown"), Err(RevealError::NoSession));
    assert_eq!(reveal(&app, "none"), Err(RevealError::NoTranscript));
    assert_eq!(reveal(&app, "relative"), Err(RevealError::NoTranscript));
    assert_eq!(reveal(&app, "notes"), Err(RevealError::NoTranscript));
    assert_eq!(reveal(&app, "around"), Err(RevealError::NoTranscript));
    assert_eq!(
        reveal(&app, "gone"),
        Err(RevealError::Missing {
            path: gone.to_str().unwrap().to_owned()
        })
    );
    assert!(matches!(
        reveal(&app, "folder"),
        Err(RevealError::Missing { .. })
    ));
    // Finder was never asked.
    assert!(selected.lock().unwrap().is_empty());
}

#[test]
fn reports_a_finder_failure_and_a_missing_database() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("session.jsonl");
    std::fs::write(&transcript, "{}\n").unwrap();
    let (app, _) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
        Err("no Finder".to_owned()),
    );
    assert_eq!(
        reveal(&app, "s1"),
        Err(RevealError::Failed {
            message: "no Finder".to_owned()
        })
    );

    let app = mock_app();
    app.manage(SessionReader::unavailable());
    app.manage(Finder::new(|_| Ok(())));
    assert_eq!(reveal(&app, "s1"), Err(RevealError::Unavailable));
}

#[test]
fn the_error_serializes_with_its_kind() {
    let json = serde_json::to_value(RevealError::Missing {
        path: "/tmp/x.jsonl".to_owned(),
    })
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "kind": "missing", "path": "/tmp/x.jsonl" })
    );
    assert_eq!(
        serde_json::to_value(RevealError::NoTranscript).unwrap(),
        serde_json::json!({ "kind": "no_transcript" })
    );
}
