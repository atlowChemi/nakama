use std::future::Future;
use std::io::Read;
use std::os::unix::net::UnixListener;
use std::sync::Arc;

use nakama_core::transcript::{InboxMessage, SentMessages};
use nakama_schema::{AttentionOption, EventKind, Source, Timestamp};

use super::*;
use crate::sessions::{Attention, SessionProcess, SessionSummary};

fn question(origin: QuestionOrigin, labels: &[&str]) -> AttentionRequest {
    AttentionRequest::Question {
        origin,
        question: "Commit these changes?".to_owned(),
        options: labels
            .iter()
            .map(|label| AttentionOption {
                label: (*label).to_owned(),
                description: None,
            })
            .collect(),
        multi_select: false,
    }
}

/// When the question's wait began, as its card sends it.
const SINCE: Timestamp = Timestamp::from_micros(10);

fn wait(request: AttentionRequest, agent_id: Option<&str>) -> Attention {
    Attention {
        request,
        since: SINCE,
        agent_id: agent_id.map(str::to_owned),
        mcp_server: None,
        tool_use_id: None,
    }
}

fn inbox(status: SessionStatus, attentions: Vec<Attention>, liveness: ProcessLiveness) -> Inbox {
    Inbox {
        summary: SessionSummary {
            key: SessionKey {
                source: Source::ClaudeCode,
                id: "s1".to_owned(),
            },
            status,
            status_since: Timestamp::from_micros(1),
            title: None,
            cwd: None,
            project_dir: None,
            start_cwd: None,
            project: None,
            tool: None,
            launcher: None,
            parent: None,
            running_tool: None,
            subagents: Vec::new(),
            attention: attentions.first().cloned(),
            attentions,
            plan: None,
            plan_at: None,
            permission_mode: None,
            effort: None,
            process: Some(SessionProcess {
                pid: 4242,
                liveness,
            }),
            transcript_path: None,
            error: None,
            end_reason: None,
            last_prompt_preview: None,
            last_message_preview: None,
            last_message_at: None,
            unread: false,
            first_event_at: Timestamp::from_micros(1),
            last_event_at: Timestamp::from_micros(1),
            last_event_kind: EventKind::TurnFinished,
        },
        socket: Some("/tmp/cc-socks/4242.sock".to_owned()),
        pid: Some(4242),
    }
}

fn asking(origin: QuestionOrigin) -> Inbox {
    inbox(
        SessionStatus::NeedsYou,
        vec![wait(question(origin, &["Commit", "Not yet"]), None)],
        ProcessLiveness::Running,
    )
}

#[test]
fn a_live_session_asking_an_end_of_turn_question_takes_one_of_its_options() {
    assert_eq!(
        target(&asking(QuestionOrigin::EndOfTurn), SINCE, "Not yet"),
        Ok(4242)
    );
}

#[test]
fn only_an_offered_option_of_an_end_of_turn_question_is_sent() {
    let session = asking(QuestionOrigin::EndOfTurn);
    assert_eq!(target(&session, SINCE, "Push"), Err(AnswerError::NotAsking));
    assert_eq!(
        target(&session, SINCE, "not yet"),
        Err(AnswerError::NotAsking)
    );
    // A message answers neither Claude Code's own question nor an MCP form (FR-15).
    for origin in [
        QuestionOrigin::AskUserQuestion,
        QuestionOrigin::McpElicitation,
    ] {
        assert_eq!(
            target(&asking(origin), SINCE, "Commit"),
            Err(AnswerError::NotAsking)
        );
    }
}

/// The session asked again since the card showed its question: the option picked on the older
/// one's card answers neither, even one the newer question offers too.
#[test]
fn an_option_for_an_older_question_does_not_answer_the_next_one() {
    let mut session = asking(QuestionOrigin::EndOfTurn);
    session.summary.attentions[0].since = Timestamp::from_micros(20);
    assert_eq!(
        target(&session, SINCE, "Commit"),
        Err(AnswerError::NotAsking)
    );
    assert_eq!(
        target(&session, Timestamp::from_micros(20), "Commit"),
        Ok(4242)
    );
}

#[test]
fn a_session_that_moved_on_or_whose_sub_agent_asks_is_not_answered() {
    let mut answered = asking(QuestionOrigin::EndOfTurn);
    answered.summary.status = SessionStatus::Working;
    assert_eq!(
        target(&answered, SINCE, "Commit"),
        Err(AnswerError::NotAsking)
    );

    let sub_agent = inbox(
        SessionStatus::NeedsYou,
        vec![wait(
            question(QuestionOrigin::EndOfTurn, &["Commit"]),
            Some("agent-1"),
        )],
        ProcessLiveness::Running,
    );
    assert_eq!(
        target(&sub_agent, SINCE, "Commit"),
        Err(AnswerError::NotAsking)
    );
}

#[test]
fn a_session_whose_process_is_not_known_to_run_is_not_answered() {
    for liveness in [ProcessLiveness::Unknown, ProcessLiveness::Exited] {
        let mut session = asking(QuestionOrigin::EndOfTurn);
        session.summary.process = Some(SessionProcess {
            pid: 4242,
            liveness,
        });
        assert_eq!(target(&session, SINCE, "Commit"), Err(AnswerError::NotLive));
    }
    let mut unnamed = asking(QuestionOrigin::EndOfTurn);
    unnamed.summary.process = None;
    unnamed.pid = None;
    assert_eq!(target(&unnamed, SINCE, "Commit"), Err(AnswerError::NotLive));
}

#[test]
fn a_missing_socket_is_its_own_error_and_the_rest_carry_their_reason() {
    assert_eq!(answer_error(MessageError::NoSocket), AnswerError::NoSocket);
    assert!(matches!(
        answer_error(MessageError::Empty),
        AnswerError::Failed { message } if message == "the message is empty"
    ));
}

#[test]
fn the_error_reaches_the_webview_tagged_by_kind() {
    assert_eq!(
        serde_json::to_value(AnswerError::NotLive).unwrap(),
        serde_json::json!({ "kind": "not_live" })
    );
    assert_eq!(
        serde_json::to_value(AnswerError::Failed {
            message: "x".to_owned()
        })
        .unwrap(),
        serde_json::json!({ "kind": "failed", "message": "x" })
    );
}

#[test]
fn a_session_that_skips_permission_prompts_is_answered_in_the_session() {
    let mut session = asking(QuestionOrigin::EndOfTurn);
    session.summary.permission_mode = Some("bypassPermissions".to_owned());
    assert_eq!(
        target(&session, SINCE, "Commit"),
        Err(AnswerError::SkipsPrompts)
    );
    session.summary.permission_mode = Some("default".to_owned());
    assert!(target(&session, SINCE, "Commit").is_ok());
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

#[test]
fn each_wait_is_answered_at_most_once() {
    let answers = Answers::default();
    let since = Timestamp::from_micros(10);
    assert_eq!(answers.claim(&key("s1"), since, "Commit"), Ok(()));
    // Again, from any window, with any option: not asking any more.
    assert_eq!(
        answers.claim(&key("s1"), since, "Not yet"),
        Err(AnswerError::NotAsking)
    );
    // Another wait of the session, or another session, is its own.
    assert_eq!(
        answers.claim(&key("s1"), Timestamp::from_micros(20), "Commit"),
        Ok(())
    );
    assert_eq!(answers.claim(&key("s2"), since, "Commit"), Ok(()));
    assert_eq!(
        answers.list(),
        vec![
            AnsweredQuestion {
                session: key("s1"),
                since,
                option: "Commit".to_owned()
            },
            AnsweredQuestion {
                session: key("s1"),
                since: Timestamp::from_micros(20),
                option: "Commit".to_owned()
            },
            AnsweredQuestion {
                session: key("s2"),
                since,
                option: "Commit".to_owned()
            },
        ]
    );
    // Nothing was sent: the wait can be answered again.
    answers.release(&key("s1"), since);
    assert_eq!(answers.claim(&key("s1"), since, "Not yet"), Ok(()));
}

#[test]
fn only_the_last_answers_are_kept() {
    let answers = Answers::default();
    for micros in 0..=u64::try_from(ANSWERED_KEPT).unwrap() {
        answers
            .claim(&key("s1"), Timestamp::from_micros(micros), "Commit")
            .unwrap();
    }
    let list = answers.list();
    assert_eq!(list.len(), ANSWERED_KEPT);
    assert_eq!(list[0].since, Timestamp::from_micros(1));
}

/// A listening socket named after this process, standing in for the session's inbox, and
/// `asking`'s session pointed at it.
fn live_inbox() -> (tempfile::TempDir, UnixListener, Inbox) {
    let dir = tempfile::tempdir().expect("temporary folder");
    let pid = std::process::id();
    let path = dir.path().join(format!("{pid}.sock"));
    let listener = UnixListener::bind(&path).expect("bind the inbox socket");
    let mut inbox = asking(QuestionOrigin::EndOfTurn);
    inbox.socket = Some(path.to_str().expect("a UTF-8 path").to_owned());
    inbox.pid = Some(pid);
    (dir, listener, inbox)
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

/// Review B: a quick reply goes through the Outbox, recorded before the session can read it, so
/// the conversation marks it "Sent from Nakama" rather than as another session's message.
#[test]
fn a_quick_reply_is_recorded_as_nakamas_before_it_is_posted() {
    let outbox = Arc::new(Outbox::new());
    let answers = Answers::default();
    let (_dir, listener, inbox) = live_inbox();
    let watching = Arc::clone(&outbox);
    let reader = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        let recorded = watching.sent_to("s1").len();
        let mut line = String::new();
        stream.read_to_string(&mut line).expect("the line");
        (recorded, line)
    });
    let (sent, kept) = block_on(send_answer(
        &outbox,
        &answers,
        &inbox,
        &key("s1"),
        SINCE,
        "Commit",
    ));
    assert_eq!(sent, Ok(()));
    assert!(kept);
    let (recorded, line) = reader.join().expect("the reader");
    assert_eq!(recorded, 1, "recorded before the session read the line");
    assert!(line.contains("Commit"));
    let prompt = InboxMessage {
        session_id: Some("s1"),
        text: "Commit",
        sent_at_ms: None,
        written_at_ms: None,
    };
    assert!(outbox.sent_by_nakama(&prompt), "marked Sent from Nakama");
    assert_eq!(answers.list().len(), 1);
}

/// A post that failed before writing (the inbox refused the connection for lack of permission,
/// or is gone) sent nothing: the wait is free again and the Outbox keeps no record.
#[test]
fn a_quick_reply_that_failed_before_writing_is_forgotten() {
    use std::os::unix::fs::PermissionsExt;
    let outbox = Outbox::new();
    let answers = Answers::default();
    let (dir, listener, inbox) = live_inbox();
    let path = inbox.socket.clone().expect("a socket");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
        .expect("take the socket's permissions away");
    let (sent, kept) = block_on(send_answer(
        &outbox,
        &answers,
        &inbox,
        &key("s1"),
        SINCE,
        "Commit",
    ));
    assert!(matches!(sent, Err(AnswerError::Failed { .. })), "{sent:?}");
    assert!(!kept);
    drop(listener);
    std::fs::remove_file(&path).expect("remove the socket");
    let (sent, kept) = block_on(send_answer(
        &outbox,
        &answers,
        &inbox,
        &key("s1"),
        SINCE,
        "Commit",
    ));
    assert!(matches!(sent, Err(AnswerError::Failed { .. })), "{sent:?}");
    assert!(!kept);
    assert!(outbox.sent().is_empty());
    assert!(answers.list().is_empty(), "the wait is free again");
    drop(dir);
}

/// One that timed out may have arrived: the wait stays answered and the record is kept.
#[test]
fn a_quick_reply_that_may_have_arrived_stays_answered() {
    let outbox = Outbox::new();
    let answers = Answers::default();
    let (_dir, listener, inbox) = live_inbox();
    // Nobody reads, and the option is larger than the socket's buffers on macOS (8 KB each way),
    // so the write never finishes and the post times out.
    let long = "x".repeat(nakama_core::replies::message::MAX_CHARS);
    let mut inbox = inbox;
    inbox.summary.attentions = vec![wait(question(QuestionOrigin::EndOfTurn, &[&long]), None)];
    let (sent, kept) = block_on(send_answer(
        &outbox,
        &answers,
        &inbox,
        &key("s1"),
        SINCE,
        &long,
    ));
    drop(listener);
    assert!(matches!(sent, Err(AnswerError::Failed { .. })), "{sent:?}");
    assert!(kept);
    assert_eq!(outbox.sent().len(), 1);
    assert_eq!(answers.list().len(), 1);
}
