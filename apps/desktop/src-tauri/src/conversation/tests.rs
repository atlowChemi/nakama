use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use nakama_core::store::Store;
use nakama_core::transcript::ItemBody;
use nakama_schema::{
    EventBody as SessionBody, ReportingTool, SCHEMA_VERSION, SessionEvent, SessionStarted, Source,
    Timestamp, TurnFinished, TurnStarted,
};
use tauri::Manager;
use tauri::async_runtime;
use tauri::test::{MockRuntime, mock_app};
use tempfile::TempDir;

use super::*;

/// The sanitized CLI transcript of `nakama-core`'s transcript tests. Its prompt, a tool's output
/// and Claude's reply each hold a marker found nowhere else.
const CLI: &str = include_str!(
    "../../../../../crates/nakama-core/src/transcript/fixtures/cli-conversation.jsonl"
);
const MARKERS: [&str; 3] = ["MARKER-PROMPT", "MARKER-OUTPUT", "MARKER-REPLY"];
/// Long enough for a loaded debug build on a busy runner.
const WAIT: Duration = Duration::from_secs(10);

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn event(session: &str, id: &str, micros: u64, body: SessionBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: key(session),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: Some("/work/project".to_owned()),
        project_dir: Some("/work/project".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

/// Session `id` started, reporting `transcript` as its transcript path.
fn started(id: &str, transcript: Option<&str>) -> SessionEvent {
    event(
        id,
        &format!("start-{id}"),
        1_000_000,
        SessionBody::SessionStarted(SessionStarted {
            transcript_path: transcript.map(str::to_owned),
            ..SessionStarted::default()
        }),
    )
}

/// A transcript line: a human prompt.
fn prompt_line(uuid: &str, text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:00.000Z",
        "message": {"role": "user", "content": text},
        "origin": {"kind": "human"},
    })
    .to_string()
}

fn append(path: &Path, line: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

/// Conversations polling every 5 ms, whose changes arrive on the returned channel.
fn conversations() -> (Conversations, mpsc::Receiver<ConversationChanged>) {
    let (send, changes) = mpsc::channel();
    let conversations = Conversations::with(
        |sink| Transcripts::new(sink).with_poll_interval(Duration::from_millis(5)),
        move |changed| {
            let _ = send.send(changed);
        },
    );
    (conversations, changes)
}

/// An app with a store at `dir` holding `events`, and conversations whose changes arrive on the
/// returned channel.
fn app_with(
    dir: &Path,
    events: &[SessionEvent],
) -> (tauri::App<MockRuntime>, mpsc::Receiver<ConversationChanged>) {
    let path = dir.join("nakama.db");
    Store::open(&path).unwrap().append_all(events).unwrap();
    let app = mock_app();
    app.manage(SessionReader::open(&path, Arc::default()));
    let (conversations, changes) = conversations();
    app.manage(conversations);
    (app, changes)
}

/// A webview of `app` labelled `label`, the window it is in being made on first use.
fn webview(app: &tauri::App<MockRuntime>, label: &str) -> Webview<MockRuntime> {
    let window = app.get_webview_window(label).unwrap_or_else(|| {
        tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::default())
            .build()
            .unwrap()
    });
    AsRef::<Webview<MockRuntime>>::as_ref(&window).clone()
}

fn open(
    app: &tauri::App<MockRuntime>,
    conversation: ConversationNumber,
    id: &str,
    agent_id: Option<&str>,
) -> Result<(), OpenConversationError> {
    open_from(app, window::MAIN, conversation, id, agent_id)
}

/// [`open`], called from the webview `label`.
fn open_from(
    app: &tauri::App<MockRuntime>,
    label: &str,
    conversation: ConversationNumber,
    id: &str,
    agent_id: Option<&str>,
) -> Result<(), OpenConversationError> {
    async_runtime::block_on(open_conversation(
        webview(app, label),
        app.state(),
        app.state(),
        conversation,
        key(id),
        agent_id.map(str::to_owned),
    ))
}

/// Changes until `done` holds for one, which is the last returned. The changes before it are
/// returned too, not left for the next call: wait for changes of several conversations, which
/// come in any order, in one call.
fn until(
    changes: &mpsc::Receiver<ConversationChanged>,
    mut done: impl FnMut(&ConversationChanged) -> bool,
) -> Vec<ConversationChanged> {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let next = changes
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("no matching change; got {seen:?}"));
        let last = done(&next);
        seen.push(next);
        if last {
            return seen;
        }
    }
}

fn is_loaded(changed: &ConversationChanged) -> bool {
    matches!(changed.change, EventBody::Loaded { .. })
}

fn appended_ids(changes: &[ConversationChanged]) -> Vec<String> {
    changes
        .iter()
        .flat_map(|changed| match &changed.change {
            EventBody::Items { appended, .. } => appended.iter().map(|i| i.id.clone()).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn opening_sends_the_transcript_from_a_reset_to_loaded() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    fs::write(&transcript, CLI).unwrap();
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );

    assert_eq!(open(&app, 7, "s1", None), Ok(()));
    let seen = until(&changes, is_loaded);
    assert!(seen.iter().all(|changed| changed.conversation == 7));
    assert_eq!(seen[0].change, EventBody::Reset);
    let shown = serde_json::to_string(&seen).unwrap();
    for marker in MARKERS {
        assert!(shown.contains(marker), "the view gets {marker}");
    }

    // A line written while it is open arrives (PRD 08 AC-2).
    append(&transcript, &prompt_line("late-1", "written later"));
    let seen = until(&changes, |changed| {
        appended_ids(std::slice::from_ref(changed)).contains(&"late-1".to_owned())
    });
    assert!(seen.iter().all(|changed| changed.conversation == 7));
}

#[test]
fn a_change_is_the_conversation_and_its_event() {
    let changed = ConversationChanged {
        conversation: 3,
        change: EventBody::Reset,
    };
    assert_eq!(
        serde_json::to_value(&changed).unwrap(),
        serde_json::json!({"conversation": 3, "change": {"event": "reset"}})
    );
}

#[test]
fn a_missing_transcript_is_reported_and_read_once_it_is_there() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("later.jsonl");
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );

    assert_eq!(open(&app, 1, "s1", None), Ok(()));
    until(&changes, |changed| {
        matches!(changed.change, EventBody::Unavailable { .. })
    });
    append(&transcript, &prompt_line("p1", "here now"));
    until(&changes, is_loaded);
}

#[test]
fn a_session_without_a_readable_transcript_path_is_refused() {
    let dir = TempDir::new().unwrap();
    let (app, changes) = app_with(
        dir.path(),
        &[
            started("none", None),
            started("relative", Some("transcripts/s.jsonl")),
            started("parent", Some("/work/../etc/s.jsonl")),
            started("text", Some("/work/notes.txt")),
        ],
    );

    assert_eq!(
        open(&app, 1, "unknown", None),
        Err(OpenConversationError::NoSession)
    );
    for id in ["none", "relative", "parent", "text"] {
        assert_eq!(
            open(&app, 1, id, None),
            Err(OpenConversationError::NoTranscript),
            "{id}"
        );
    }
    assert!(changes.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn only_the_main_window_opens_or_closes_a_conversation() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    append(&transcript, &prompt_line("p1", "first"));
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );

    assert_eq!(
        open_from(&app, "popover", 1, "s1", None),
        Err(OpenConversationError::NotMainWindow)
    );
    assert!(changes.recv_timeout(Duration::from_millis(100)).is_err());

    assert_eq!(open(&app, 1, "s1", None), Ok(()));
    until(&changes, is_loaded);
    close_conversation(webview(&app, "popover"), app.state(), 1);
    append(&transcript, &prompt_line("p2", "still read"));
    until(&changes, |changed| {
        appended_ids(std::slice::from_ref(changed)).contains(&"p2".to_owned())
    });
}

/// A close that arrives while an open is still looking its session up wins: the open opens
/// nothing, and no thread goes on reading.
#[test]
fn a_close_during_an_open_leaves_nothing_running() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    append(&transcript, &prompt_line("p1", "first"));
    let (conversations, changes) = conversations();
    let source = || TranscriptSource::Session {
        path: transcript.clone(),
    };

    let opening = conversations.begin(1);
    conversations.close(1);
    assert!(!conversations.open(&opening, source()));

    // Of two opens of one number, the one begun last opens; the other, done later, does not.
    let first = conversations.begin(2);
    let second = conversations.begin(2);
    assert!(conversations.open(&second, source()));
    assert!(!conversations.open(&first, source()));
    let seen = until(&changes, is_loaded);
    assert!(seen.iter().all(|changed| changed.conversation == 2));
    assert_eq!(
        seen.iter()
            .filter(|changed| changed.change == EventBody::Reset)
            .count(),
        1,
        "{seen:?}"
    );

    // An open that failed leaves no ticket behind: the next open of the number opens.
    let failed = conversations.begin(3);
    conversations.abandon(&failed);
    assert!(conversations.open(&conversations.begin(3), source()));
    until(&changes, |changed| {
        changed.conversation == 3 && is_loaded(changed)
    });

    conversations.close(2);
    conversations.close(3);
    while changes.recv_timeout(Duration::from_millis(50)).is_ok() {}
    append(&transcript, &prompt_line("p2", "after the closes"));
    assert!(changes.recv_timeout(Duration::from_millis(200)).is_err());
}

/// A reload closes every conversation, and cancels an open under way.
#[test]
fn closing_all_stops_every_conversation() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    append(&transcript, &prompt_line("p1", "first"));
    let (conversations, changes) = conversations();
    let source = || TranscriptSource::Session {
        path: transcript.clone(),
    };
    assert!(conversations.open(&conversations.begin(1), source()));
    assert!(conversations.open(&conversations.begin(2), source()));
    // Each is read on a thread of its own, so they load in either order.
    let mut loaded = HashSet::new();
    until(&changes, |changed| {
        if is_loaded(changed) {
            loaded.insert(changed.conversation);
        }
        loaded.len() == 2
    });
    let opening = conversations.begin(3);

    conversations.close_all();
    assert!(!conversations.open(&opening, source()));
    while changes.recv_timeout(Duration::from_millis(50)).is_ok() {}
    append(&transcript, &prompt_line("p2", "after the reload"));
    assert!(changes.recv_timeout(Duration::from_millis(200)).is_err());

    // The new page opens its own.
    assert!(conversations.open(&conversations.begin(1), source()));
    until(&changes, is_loaded);
}

#[test]
fn without_a_database_nothing_opens() {
    let app = mock_app();
    app.manage(SessionReader::unavailable());
    let (conversations, _changes) = conversations();
    app.manage(conversations);
    assert_eq!(
        open(&app, 1, "s1", None),
        Err(OpenConversationError::Unavailable)
    );
}

#[test]
fn a_subagent_is_read_from_its_own_transcript() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    fs::write(&transcript, "").unwrap();
    let agents = dir.path().join("s1").join("subagents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(
        agents.join("agent-a1.jsonl"),
        format!("{}\n", prompt_line("sub-1", "the sub-agent's task")),
    )
    .unwrap();
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );

    assert_eq!(open(&app, 2, "s1", Some("a1")), Ok(()));
    let seen = until(&changes, is_loaded);
    assert_eq!(appended_ids(&seen), ["sub-1"]);
    let EventBody::Items { appended, .. } = &seen[1].change else {
        panic!("items: {seen:?}");
    };
    assert!(matches!(appended[0].body, ItemBody::Prompt(_)));
}

#[test]
fn nothing_is_read_after_a_close() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    append(&transcript, &prompt_line("p1", "first"));
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );
    assert_eq!(open(&app, 1, "s1", None), Ok(()));
    until(&changes, is_loaded);

    close_conversation(webview(&app, window::MAIN), app.state(), 1);
    // What was queued before the close may still arrive; nothing read after it does.
    while changes.recv_timeout(Duration::from_millis(50)).is_ok() {}
    append(&transcript, &prompt_line("p2", "after the close"));
    assert!(changes.recv_timeout(Duration::from_millis(200)).is_err());
}

/// The sink only queues: a webview that does not take events holds up no open, close or other
/// conversation's reading.
#[test]
fn a_stalled_webview_holds_up_no_command_or_conversation() {
    let dir = TempDir::new().unwrap();
    let (first, second) = (dir.path().join("a.jsonl"), dir.path().join("b.jsonl"));
    append(&first, &prompt_line("a1", "a"));
    append(&second, &prompt_line("b1", "b"));
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let (send, changes) = mpsc::channel();
    let conversations = Conversations::with(
        |sink| Transcripts::new(sink).with_poll_interval(Duration::from_millis(5)),
        move |changed| {
            // The webview stalls until released.
            let _ = released.lock().unwrap().recv();
            let _ = send.send(changed);
        },
    );

    let begun = Instant::now();
    let read = |conversation, path: &Path| {
        let source = TranscriptSource::Session {
            path: path.to_path_buf(),
        };
        assert!(conversations.open(&conversations.begin(conversation), source));
    };
    read(1, &first);
    read(2, &second);
    // Let both conversations read, and send, while nothing is emitted.
    std::thread::sleep(Duration::from_millis(100));
    append(&first, &prompt_line("a2", "more"));
    std::thread::sleep(Duration::from_millis(50));
    conversations.close(1);
    read(1, &first);
    conversations.close(2);
    assert!(
        begun.elapsed() < Duration::from_secs(2),
        "{:?}",
        begun.elapsed()
    );

    // Released, the queue empties in order.
    let mut got = Vec::new();
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let _ = release.send(());
        if let Ok(changed) = changes.recv_timeout(Duration::from_millis(20)) {
            got.push(changed);
            if got
                .iter()
                .filter(|c| c.conversation == 1 && is_loaded(c))
                .count()
                == 2
            {
                break;
            }
        }
    }
    let ids = appended_ids(&got);
    assert!(ids.contains(&"b1".to_owned()), "{ids:?}");
    assert_eq!(
        ids.iter()
            .filter(|id| id.starts_with('a'))
            .collect::<Vec<_>>(),
        ["a1", "a2", "a1", "a2"],
        "the first open's read, then the second open's"
    );
}

/// PRD 08 AC-6, with the conversation opened through the app's command while its session goes
/// on: no transcript text reaches the database.
#[test]
fn opening_a_conversation_writes_no_transcript_text_to_the_database() {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let transcript = dir.path().join("s1.jsonl");
    fs::write(&transcript, CLI).unwrap();
    let (app, changes) = app_with(&data, &[started("s1", Some(transcript.to_str().unwrap()))]);

    assert_eq!(open(&app, 1, "s1", None), Ok(()));
    let seen = until(&changes, is_loaded);
    let shown = serde_json::to_string(&seen).unwrap();
    for marker in MARKERS {
        assert!(shown.contains(marker), "the view gets {marker}");
    }

    // The session goes on, and its transcript grows, while the conversation is open.
    let mut store = Store::open(&data.join("nakama.db")).unwrap();
    store
        .append(&event(
            "s1",
            "e2",
            2_000_000,
            SessionBody::TurnStarted(TurnStarted::default()),
        ))
        .unwrap();
    append(
        &transcript,
        &prompt_line("late", "MARKER-LATE written later"),
    );
    until(&changes, |changed| {
        serde_json::to_string(changed)
            .unwrap()
            .contains("MARKER-LATE")
    });
    store
        .append(&event(
            "s1",
            "e3",
            3_000_000,
            SessionBody::TurnFinished(TurnFinished::default()),
        ))
        .unwrap();
    // The reader's own reads of the session, while it is open.
    async_runtime::block_on(app.state::<SessionReader>().get(key("s1"))).unwrap();
    close_conversation(webview(&app, window::MAIN), app.state(), 1);
    drop(store);
    drop(app);

    let mut bytes = Vec::new();
    for entry in fs::read_dir(&data).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            bytes.extend(fs::read(&path).unwrap());
        }
    }
    let contains = |needle: &str| {
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    assert!(contains("s1.jsonl"), "the scan reads the database");
    for marker in MARKERS.iter().chain(&["MARKER-LATE"]) {
        assert!(!contains(marker), "{marker} reached the database");
    }
}

/// A 1×1 PNG, made for these tests.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// A human prompt holding one image of `media_type`.
fn image_line(uuid: &str, media_type: &str) -> String {
    serde_json::json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:00.000Z",
        "message": {"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": media_type, "data": PNG}}
        ]},
    })
    .to_string()
}

fn image_from(
    app: &tauri::App<MockRuntime>,
    label: &str,
    id: &str,
    at: ImageAt,
) -> Result<ImageData, ConversationImageError> {
    async_runtime::block_on(conversation_image(
        webview(app, label),
        app.state(),
        key(id),
        None,
        at,
    ))
}

#[test]
fn an_image_is_read_by_its_place_only_for_the_main_window() {
    let dir = TempDir::new().unwrap();
    let transcript = dir.path().join("s1.jsonl");
    append(&transcript, &image_line("p1", "image/png"));
    append(&transcript, &image_line("p2", "image/svg+xml"));
    let (app, changes) = app_with(
        dir.path(),
        &[started("s1", Some(transcript.to_str().unwrap()))],
    );
    assert_eq!(open(&app, 1, "s1", None), Ok(()));
    let seen = until(&changes, is_loaded);
    let images: Vec<_> = seen
        .iter()
        .filter_map(|changed| match &changed.change {
            EventBody::Items { appended, .. } => Some(appended.clone()),
            _ => None,
        })
        .flatten()
        .map(|item| match item.body {
            ItemBody::Prompt(prompt) => prompt.images,
            other => panic!("not a prompt: {other:?}"),
        })
        .collect();
    let at = images[0][0].at.expect("a PNG has a place");
    assert_eq!(images[1][0].at, None, "an SVG has none");

    let image = image_from(&app, window::MAIN, "s1", at).unwrap();
    assert_eq!(image.base64, PNG);
    assert_eq!(
        image_from(&app, "popover", "s1", at),
        Err(ConversationImageError::NotMainWindow)
    );
    assert_eq!(
        image_from(&app, window::MAIN, "unknown", at),
        Err(ConversationImageError::NoSession)
    );
    // The SVG's line, named by a made-up place.
    let svg = ImageAt {
        line_at: at.line_at + u64::from(at.line_bytes) + 1,
        line_bytes: u32::try_from(image_line("p2", "image/svg+xml").len()).unwrap(),
        ..at
    };
    assert_eq!(
        image_from(&app, window::MAIN, "s1", svg),
        Err(ConversationImageError::NotShown)
    );
    assert_eq!(
        image_from(&app, window::MAIN, "s1", ImageAt { block: 1, ..at }),
        Err(ConversationImageError::Gone)
    );
}

#[test]
fn images_are_read_a_few_at_a_time() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("s1.jsonl");
    let line = image_line("p1", "image/png");
    append(&path, &line);
    let source = TranscriptSource::Session { path };
    let at = ImageAt {
        line_at: 0,
        line_bytes: u32::try_from(line.len()).unwrap(),
        block: 0,
        part: None,
        bytes: 68,
    };
    let reads = Semaphore::new(1);
    async_runtime::block_on(async {
        let held = reads.acquire().await.unwrap();
        // While every permit is taken, a read waits.
        let waiting = tokio::time::timeout(
            Duration::from_millis(100),
            read_limited(&reads, source.clone(), at),
        )
        .await;
        assert!(waiting.is_err(), "a read went past the limit");
        drop(held);
        let image = read_limited(&reads, source, at).await.unwrap();
        assert_eq!(image.base64, PNG);
        // Its permit is given back.
        assert_eq!(reads.available_permits(), 1);
    });
    assert_eq!(READS.available_permits(), IMAGE_READS);
}
