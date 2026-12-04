//! The command and event stream (PRD 08 AC-2, FR-6, FR-8).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{CLI, prompt_line, tool_result_line, tool_use_line};
use crate::transcript::text;
use crate::transcript::{
    Command, Conversation, ConversationMeta, Event, EventBody, ITEMS_PER_EVENT, ItemBody,
    MAX_BYTES_PER_READ, ToolStatus, TranscriptSource, Transcripts, Unavailable, subagent_meta,
    subagent_transcript,
};

fn append(path: &Path, lines: &[String]) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn session(path: &Path) -> TranscriptSource {
    TranscriptSource::Session {
        path: path.to_owned(),
    }
}

fn appended(events: &[EventBody]) -> Vec<String> {
    events
        .iter()
        .flat_map(|event| match event {
            EventBody::Items { appended, .. } => appended.iter().map(|i| i.id.clone()).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_first_poll_loads_every_item_then_says_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    fs::write(&path, CLI).unwrap();
    let mut conversation = Conversation::open(&session(&path), None);
    let events = conversation.poll();
    assert_eq!(appended(&events).len(), conversation.items().len());
    assert!(
        matches!(events.last(), Some(EventBody::Loaded { stats }) if stats.unknown_total() == 2)
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, EventBody::Meta { meta }
        if meta.title.as_deref() == Some("Example terminal session")))
    );
    assert!(conversation.poll().is_empty(), "nothing new, nothing sent");
}

#[test]
fn appended_lines_and_results_arrive_as_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "hello")]);
    let mut conversation = Conversation::open(&session(&path), None);
    conversation.poll();

    append(&path, &[tool_use_line("a1", "t1")]);
    let events = conversation.poll();
    assert_eq!(appended(&events), ["a1"]);
    let EventBody::Items { usage, .. } = &events[0] else {
        panic!("items");
    };
    assert_eq!(usage.len(), 1);

    append(&path, &[tool_result_line("r1", "t1")]);
    let events = conversation.poll();
    let [
        EventBody::Items {
            appended, updated, ..
        },
    ] = events.as_slice()
    else {
        panic!("one items event: {events:?}");
    };
    assert!(appended.is_empty());
    assert_eq!(updated.len(), 1);
    let ItemBody::ToolCall(call) = &updated[0].body else {
        panic!("the call");
    };
    assert_eq!(updated[0].id, "a1");
    assert_eq!(call.status, ToolStatus::Succeeded);
    assert_eq!(call.duration_ms, Some(2500));
}

#[test]
fn a_long_transcript_loads_in_several_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let lines: Vec<String> = (0..=ITEMS_PER_EVENT * 2)
        .map(|n| prompt_line(&format!("p{n}"), "hi"))
        .collect();
    append(&path, &lines);
    let mut conversation = Conversation::open(&session(&path), None);
    let events = conversation.poll();
    let sizes: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            EventBody::Items { appended, .. } => Some(appended.len()),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [ITEMS_PER_EVENT, ITEMS_PER_EVENT, 1]);
}

#[test]
fn a_replaced_transcript_resets_the_items() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "one"), prompt_line("p2", "two")]);
    let mut conversation = Conversation::open(&session(&path), None);
    conversation.poll();
    fs::write(&path, format!("{}\n", prompt_line("p9", "new"))).unwrap();
    let events = conversation.poll();
    assert_eq!(events[0], EventBody::Reset);
    assert_eq!(appended(&events), ["p9"]);
    assert_eq!(conversation.items().len(), 1);
}

#[test]
fn a_missing_transcript_says_so_once_and_loads_when_it_appears() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let mut conversation = Conversation::open(&session(&path), None);
    assert_eq!(
        conversation.poll(),
        [
            EventBody::Reset,
            EventBody::Meta {
                meta: ConversationMeta::default()
            },
            EventBody::Unavailable {
                reason: Unavailable::Missing
            }
        ]
    );
    assert!(conversation.poll().is_empty());
    append(&path, &[prompt_line("p1", "here")]);
    let events = conversation.poll();
    assert_eq!(appended(&events), ["p1"]);
    assert!(matches!(events.last(), Some(EventBody::Loaded { .. })));
}

#[test]
fn a_subagent_transcript_is_found_beside_its_session() {
    let dir = tempfile::tempdir().unwrap();
    let session_path = dir.path().join("abc.jsonl");
    let folder = dir.path().join("abc").join("subagents");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("agent-a01.jsonl"),
        super::DESKTOP_SUBAGENT.replace("a0000000000000002", "a01"),
    )
    .unwrap();
    fs::write(
        folder.join("agent-a01.meta.json"),
        r#"{"agentType":"general-purpose","description":"List files in folder","toolUseId":"toolu_d09","finished":true,"spawnDepth":1}"#,
    )
    .unwrap();
    assert_eq!(
        subagent_transcript(&session_path, "a01"),
        Some(folder.join("agent-a01.jsonl"))
    );
    assert_eq!(subagent_transcript(&session_path, "../x"), None);
    assert_eq!(subagent_transcript(&session_path, ""), None);
    let meta = subagent_meta(&session_path, "a01").unwrap().unwrap();
    assert_eq!(meta.description.as_deref(), Some("List files in folder"));
    assert_eq!(meta.agent_type.as_deref(), Some("general-purpose"));
    assert_eq!(meta.tool_use_id.as_deref(), Some("toolu_d09"));
    assert_eq!(meta.finished, Some(true));
    assert_eq!(subagent_meta(&session_path, "a02").unwrap(), None);

    let source = TranscriptSource::Subagent {
        session_transcript: session_path.clone(),
        agent_id: "a01".to_owned(),
    };
    let mut conversation = Conversation::open(&source, None);
    conversation.poll();
    assert_eq!(conversation.items().len(), 3);

    let invalid = TranscriptSource::Subagent {
        session_transcript: session_path,
        agent_id: "../../etc".to_owned(),
    };
    assert_eq!(
        Conversation::open(&invalid, None).poll(),
        [
            EventBody::Reset,
            EventBody::Meta {
                meta: ConversationMeta::default()
            },
            EventBody::Unavailable {
                reason: Unavailable::Missing
            }
        ]
    );
}

#[test]
fn commands_and_events_have_a_stable_json_shape() {
    let command: Command = serde_json::from_str(
        r#"{"command":"open","conversation":7,"source":{"type":"session","path":"/t.jsonl"}}"#,
    )
    .unwrap();
    assert_eq!(
        command,
        Command::Open {
            conversation: 7,
            source: TranscriptSource::Session {
                path: PathBuf::from("/t.jsonl")
            }
        }
    );
    let command: Command = serde_json::from_str(r#"{"command":"close","conversation":7}"#).unwrap();
    assert_eq!(command, Command::Close { conversation: 7 });
    let event = serde_json::to_value(Event {
        conversation: 7,
        body: EventBody::Unavailable {
            reason: Unavailable::Missing,
        },
    })
    .unwrap();
    assert_eq!(
        event,
        serde_json::json!({"conversation": 7, "event": "unavailable", "reason": "missing"})
    );
}

/// Waits up to `limit` for an event `matches` accepts, and says how long it took.
fn wait_for(
    events: &mpsc::Receiver<Event>,
    limit: Duration,
    mut matches: impl FnMut(&Event) -> bool,
) -> Option<Duration> {
    let start = Instant::now();
    while let Some(left) = limit.checked_sub(start.elapsed()) {
        match events.recv_timeout(left) {
            Ok(event) if matches(&event) => return Some(start.elapsed()),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn has_item(event: &Event, id: &str) -> bool {
    matches!(&event.body, EventBody::Items { appended, .. }
        if appended.iter().any(|item| item.id == id))
}

/// PRD 08 AC-2: a line appended to an open transcript shows within a second.
#[test]
fn an_appended_line_reaches_the_ui_within_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "hello")]);
    let (send, events) = mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let transcripts = Transcripts::new(move |event| {
        let _ = send.lock().unwrap().send(event);
    });
    transcripts.handle(Command::Open {
        conversation: 1,
        source: session(&path),
    });
    assert!(
        wait_for(&events, Duration::from_secs(5), |event| matches!(
            event.body,
            EventBody::Loaded { .. }
        ))
        .is_some()
    );

    append(&path, &[prompt_line("p2", "appended")]);
    let took = wait_for(&events, Duration::from_secs(5), |event| {
        event.conversation == 1 && has_item(event, "p2")
    })
    .expect("the appended line");
    assert!(took < Duration::from_secs(1), "took {took:?}");

    transcripts.handle(Command::Close { conversation: 1 });
    append(&path, &[prompt_line("p3", "after close")]);
    assert_eq!(
        wait_for(&events, Duration::from_millis(800), |event| has_item(
            event, "p3"
        )),
        None,
        "no event after close"
    );
}

#[test]
fn reopening_a_conversation_reads_the_new_source() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.jsonl");
    let second = dir.path().join("b.jsonl");
    append(&first, &[prompt_line("a1", "first")]);
    append(&second, &[prompt_line("b1", "second")]);
    let (send, events) = mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let transcripts = Transcripts::new(move |event| {
        let _ = send.lock().unwrap().send(event);
    })
    .with_poll_interval(Duration::from_millis(20));
    transcripts.handle(Command::Open {
        conversation: 3,
        source: session(&first),
    });
    assert!(wait_for(&events, Duration::from_secs(5), |e| has_item(e, "a1")).is_some());
    transcripts.handle(Command::Open {
        conversation: 3,
        source: session(&second),
    });
    // The new source starts over: a reset comes before its first item.
    let mut since_reset = None;
    assert!(
        wait_for(&events, Duration::from_secs(5), |e| {
            if e.body == EventBody::Reset {
                since_reset = Some(Vec::new());
            } else if let Some(seen) = since_reset.as_mut() {
                seen.push(has_item(e, "b1"));
            }
            has_item(e, "b1")
        })
        .is_some()
    );
    assert_eq!(since_reset, Some(vec![true]), "b1 right after a reset");
    append(&first, &[prompt_line("a2", "old source")]);
    assert_eq!(
        wait_for(&events, Duration::from_millis(300), |e| has_item(e, "a2")),
        None
    );
    drop(transcripts);
}

#[test]
fn every_open_starts_with_a_reset_then_the_facts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "hello")]);
    let events = Conversation::open(&session(&path), None).poll();
    assert_eq!(events[0], EventBody::Reset);
    assert!(matches!(events[1], EventBody::Items { .. }));
    assert!(matches!(events[2], EventBody::Meta { .. }));
    assert!(matches!(events[3], EventBody::Loaded { .. }));
}

#[test]
fn a_line_cut_short_by_a_crash_does_not_hide_the_next_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "before")]);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(br#"{"type":"user","message":{"ro"#).unwrap();
    let mut conversation = Conversation::open(&session(&path), None);
    assert_eq!(appended(&conversation.poll()), ["p1"]);
    // The writer restarted and wrote whole lines after the fragment.
    append(
        &path,
        &[prompt_line("p2", "after"), prompt_line("p3", "later")],
    );
    let events = conversation.poll();
    assert_eq!(appended(&events), ["p2", "p3"]);
    let Some(EventBody::Items { stats, .. }) = events.first() else {
        panic!("items");
    };
    assert_eq!(stats.malformed, 1, "the joined fragment");
}

#[test]
fn a_long_first_read_goes_on_over_several_polls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let text = "w".repeat(512 * 1024);
    let lines: Vec<String> = (0..24)
        .map(|n| prompt_line(&format!("p{n}"), &text))
        .collect();
    append(&path, &lines);
    let mut conversation = Conversation::open(&session(&path), None);
    let first = conversation.poll();
    assert!(conversation.has_more());
    assert!(
        !first
            .iter()
            .any(|event| matches!(event, EventBody::Loaded { .. })),
        "not loaded yet"
    );
    let mut ids = appended(&first);
    while conversation.has_more() {
        ids.extend(appended(&conversation.poll()));
    }
    assert_eq!(ids.len(), 24);
    assert_eq!(conversation.items().len(), 24);
}

/// A close that returns while an event is being sent must wait for it: nothing is sent after.
#[test]
fn closing_waits_for_an_event_being_sent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "hello")]);
    let (entered, sending) = mpsc::channel();
    let entered = std::sync::Mutex::new(entered);
    let sent_at = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = std::sync::Arc::clone(&sent_at);
    let transcripts = Transcripts::new(move |_event| {
        let _ = entered.lock().unwrap().send(());
        std::thread::sleep(Duration::from_millis(100));
        record.lock().unwrap().push(Instant::now());
    });
    transcripts.handle(Command::Open {
        conversation: 1,
        source: session(&path),
    });
    sending.recv_timeout(Duration::from_secs(5)).unwrap();
    transcripts.handle(Command::Close { conversation: 1 });
    let closed_at = Instant::now();
    std::thread::sleep(Duration::from_millis(400));
    let sent_at = sent_at.lock().unwrap();
    assert!(!sent_at.is_empty());
    assert!(
        sent_at.iter().all(|at| *at <= closed_at),
        "an event was sent after close returned"
    );
}

/// A fragment a crashed writer left, with the next line written after it, both there before the
/// conversation is opened: the line after the fragment is still read. The same after a reset.
#[test]
fn a_fragment_and_the_line_after_it_read_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let crashed = |first: &str, next: &str| {
        format!(
            "{}\n{}{}\n",
            prompt_line(first, "before"),
            r#"{"type":"user","message":{"content":[{"type":"text","text":"cut"#,
            prompt_line(next, "after")
        )
    };
    fs::write(&path, crashed("p1", "p2")).unwrap();
    let mut conversation = Conversation::open(&session(&path), None);
    let events = conversation.poll();
    assert_eq!(appended(&events), ["p1", "p2"]);
    let Some(EventBody::Loaded { stats }) = events.last() else {
        panic!("loaded");
    };
    assert_eq!(stats.malformed, 1);

    fs::write(&path, crashed("q1", "q2")).unwrap();
    let events = conversation.poll();
    assert_eq!(events[0], EventBody::Reset);
    assert_eq!(appended(&events), ["q1", "q2"]);
}

/// A writer that stopped mid-character, then a new line once it restarted.
/// Finding the whole line after a fragment parses each start to the line's end; the bytes parsed
/// in all are bounded, so a long corrupt line costs at most that budget, not a parse per start.
#[test]
fn finding_the_line_after_a_fragment_is_bounded() {
    let whole = prompt_line("p2", "b");
    let line = format!(r#"{{"type":"user","message":{{"content":"cut{whole}"#);
    let start = line.len() - whole.len();
    // The starts nested in the whole line are tried first, from the right, each to the end.
    let nested: usize = (start + 1..line.len())
        .filter(|&at| line[at..].starts_with("{\""))
        .map(|at| line.len() - at)
        .sum();
    assert!(nested > 0);
    assert_eq!(
        text::trailing_line_within(line.as_bytes(), nested + whole.len()),
        Some(start)
    );
    assert_eq!(
        text::trailing_line_within(line.as_bytes(), nested + whole.len() - 1),
        None,
        "past the budget"
    );
    assert_eq!(text::trailing_line(line.as_bytes()), Some(start));
}

#[test]
fn a_fragment_cut_mid_character_does_not_hide_the_next_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "a")]);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(br#"{"type":"user","message":{"content":""#)
        .unwrap();
    file.write_all(&"é".as_bytes()[..1]).unwrap();
    let mut conversation = Conversation::open(&session(&path), None);
    assert_eq!(appended(&conversation.poll()), ["p1"]);
    append(&path, &[prompt_line("p2", "b")]);
    assert_eq!(appended(&conversation.poll()), ["p2"]);
}

/// A character split by the per-poll limit comes whole.
#[test]
fn a_character_split_by_the_poll_limit_comes_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let first = prompt_line("p1", "a");
    let head = r#"{"type":"user","uuid":"p2","timestamp":"2026-12-03T10:00:00.000Z","sessionId":"s1","origin":{"kind":"human"},"message":{"role":"user","content":""#;
    // The second line's `é` starts at the last byte the first poll reads.
    let pad = MAX_BYTES_PER_READ - 1 - first.len() - 1 - head.len();
    let text = format!("{}é{}", "x".repeat(pad), "y".repeat(10));
    let all = format!("{first}\n{head}{text}\"}}}}\n");
    assert_eq!(
        &all.as_bytes()[MAX_BYTES_PER_READ - 1..=MAX_BYTES_PER_READ],
        "é".as_bytes()
    );
    fs::write(&path, all).unwrap();
    let mut conversation = Conversation::open(&session(&path), None);
    let mut ids = appended(&conversation.poll());
    assert!(conversation.has_more());
    while conversation.has_more() {
        ids.extend(appended(&conversation.poll()));
    }
    assert_eq!(ids, ["p1", "p2"]);
    let ItemBody::Prompt(prompt) = &conversation.items()[1].body else {
        panic!("a prompt");
    };
    assert_eq!(prompt.text, text);
}

/// A rewrite after the first read: a reset, the facts again, and the end of the new read.
#[test]
fn a_reset_after_loading_sends_the_facts_and_loaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &[prompt_line("p1", "a")]);
    let mut conversation = Conversation::open(&session(&path), None);
    conversation.poll();
    fs::write(&path, format!("{}\n", prompt_line("p9", "b"))).unwrap();
    let events = conversation.poll();
    assert_eq!(events[0], EventBody::Reset);
    assert_eq!(appended(&events), ["p9"]);
    assert!(matches!(events[events.len() - 2], EventBody::Meta { .. }));
    assert!(matches!(events.last(), Some(EventBody::Loaded { .. })));
    assert!(conversation.poll().is_empty(), "loaded once per read");
}

/// Opens and closes of one conversation from several threads at once never leave it open, and
/// nothing is sent once the last close returns.
#[test]
fn concurrent_opens_and_a_close_leave_nothing_running() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<PathBuf> = (0..4)
        .map(|n| {
            let path = dir.path().join(format!("{n}.jsonl"));
            append(&path, &[prompt_line(&format!("s{n}"), "start")]);
            path
        })
        .collect();
    let (send, events) = mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let transcripts = Transcripts::new(move |event| {
        let _ = send.lock().unwrap().send(event);
    })
    .with_poll_interval(Duration::from_millis(5));
    std::thread::scope(|scope| {
        for (n, path) in paths.iter().enumerate() {
            let transcripts = &transcripts;
            scope.spawn(move || {
                for round in 0..25 {
                    if (n + round) % 3 == 0 {
                        transcripts.handle(Command::Close { conversation: 1 });
                    } else {
                        transcripts.handle(Command::Open {
                            conversation: 1,
                            source: session(path),
                        });
                    }
                }
            });
        }
    });
    transcripts.handle(Command::Close { conversation: 1 });
    while events.try_recv().is_ok() {}
    for (n, path) in paths.iter().enumerate() {
        append(path, &[prompt_line(&format!("late{n}"), "after close")]);
    }
    assert!(
        events.recv_timeout(Duration::from_millis(300)).is_err(),
        "an event after the last close"
    );
}

/// Two opens of one conversation at once, on different transcripts: once both have returned,
/// only the transcript opened last is read. Nothing of the other arrives after that, not even
/// the rest of a read under way when it was replaced, and nothing appended to it later.
#[test]
fn concurrent_opens_of_one_conversation_leave_only_the_last_running() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};

    let dir = tempfile::tempdir().unwrap();
    // Long transcripts, so the first read is still under way when the other open replaces it.
    let paths: Vec<(&str, PathBuf)> = ["a", "b"]
        .into_iter()
        .map(|name| {
            let path = dir.path().join(format!("{name}.jsonl"));
            let lines: Vec<String> = (0..2_000)
                .map(|n| prompt_line(&format!("{name}{n}"), "start"))
                .collect();
            append(&path, &lines);
            (name, path)
        })
        .collect();
    let returned = Arc::new(AtomicBool::new(false));
    let (send, events) = mpsc::channel::<(bool, Event)>();
    let send = std::sync::Mutex::new(send);
    let flag = Arc::clone(&returned);
    let transcripts = Transcripts::new(move |event| {
        let after = flag.load(Ordering::SeqCst);
        let _ = send.lock().unwrap().send((after, event));
    })
    .with_poll_interval(Duration::from_millis(5));
    for round in 0..20 {
        returned.store(false, Ordering::SeqCst);
        let barrier = Barrier::new(2);
        std::thread::scope(|scope| {
            for (_, path) in &paths {
                let (transcripts, barrier) = (&transcripts, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    transcripts.handle(Command::Open {
                        conversation: round,
                        source: session(path),
                    });
                });
            }
        });
        returned.store(true, Ordering::SeqCst);
        for (name, path) in &paths {
            append(path, &[prompt_line(&format!("{name}-late{round}"), "late")]);
        }
        // Whichever open was carried out last reads its late line; the other sends nothing.
        let mut after = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut winner = None;
        while winner.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok((late, event)) = events.recv_timeout(left) else {
                break;
            };
            if !late {
                continue;
            }
            assert_eq!(event.conversation, round);
            let ids = appended(std::slice::from_ref(&event.body));
            winner = winner.or_else(|| {
                ids.iter()
                    .find(|id| id.ends_with(&format!("-late{round}")))
                    .map(|id| id[..1].to_owned())
            });
            after.extend(ids);
        }
        let winner = winner.expect("the late line of the transcript opened last");
        // Anything still in flight from the other transcript would arrive within a few polls.
        while let Ok((late, event)) = events.recv_timeout(Duration::from_millis(100)) {
            assert!(late);
            after.extend(appended(std::slice::from_ref(&event.body)));
        }
        let strays: Vec<&String> = after.iter().filter(|id| !id.starts_with(&winner)).collect();
        assert!(
            strays.is_empty(),
            "round {round}: the replaced transcript sent {} items after both opens returned",
            strays.len()
        );
        transcripts.handle(Command::Close {
            conversation: round,
        });
        while events.try_recv().is_ok() {}
    }
}
