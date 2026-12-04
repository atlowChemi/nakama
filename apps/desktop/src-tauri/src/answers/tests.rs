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

fn wait(request: AttentionRequest, agent_id: Option<&str>) -> Attention {
    Attention {
        request,
        since: Timestamp::from_micros(10),
        agent_id: agent_id.map(str::to_owned),
        mcp_server: None,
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
        target(&asking(QuestionOrigin::EndOfTurn), "Not yet"),
        Ok((4242, Timestamp::from_micros(10)))
    );
}

#[test]
fn only_an_offered_option_of_an_end_of_turn_question_is_sent() {
    let session = asking(QuestionOrigin::EndOfTurn);
    assert_eq!(target(&session, "Push"), Err(AnswerError::NotAsking));
    assert_eq!(target(&session, "not yet"), Err(AnswerError::NotAsking));
    // A message answers neither Claude Code's own question nor an MCP form (FR-15).
    for origin in [
        QuestionOrigin::AskUserQuestion,
        QuestionOrigin::McpElicitation,
    ] {
        assert_eq!(
            target(&asking(origin), "Commit"),
            Err(AnswerError::NotAsking)
        );
    }
}

#[test]
fn a_session_that_moved_on_or_whose_sub_agent_asks_is_not_answered() {
    let mut answered = asking(QuestionOrigin::EndOfTurn);
    answered.summary.status = SessionStatus::Working;
    assert_eq!(target(&answered, "Commit"), Err(AnswerError::NotAsking));

    let sub_agent = inbox(
        SessionStatus::NeedsYou,
        vec![wait(
            question(QuestionOrigin::EndOfTurn, &["Commit"]),
            Some("agent-1"),
        )],
        ProcessLiveness::Running,
    );
    assert_eq!(target(&sub_agent, "Commit"), Err(AnswerError::NotAsking));
}

#[test]
fn a_session_whose_process_is_not_known_to_run_is_not_answered() {
    for liveness in [ProcessLiveness::Unknown, ProcessLiveness::Exited] {
        let mut session = asking(QuestionOrigin::EndOfTurn);
        session.summary.process = Some(SessionProcess {
            pid: 4242,
            liveness,
        });
        assert_eq!(target(&session, "Commit"), Err(AnswerError::NotLive));
    }
    let mut unnamed = asking(QuestionOrigin::EndOfTurn);
    unnamed.summary.process = None;
    unnamed.pid = None;
    assert_eq!(target(&unnamed, "Commit"), Err(AnswerError::NotLive));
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
    assert_eq!(target(&session, "Commit"), Err(AnswerError::SkipsPrompts));
    session.summary.permission_mode = Some("default".to_owned());
    assert!(target(&session, "Commit").is_ok());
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

#[test]
fn a_post_that_may_have_arrived_keeps_the_wait_answered() {
    let path = std::path::PathBuf::from("/tmp/x.sock");
    assert!(may_have_arrived(&MessageError::TimedOut(path.clone())));
    assert!(may_have_arrived(&MessageError::Io(
        path.clone(),
        std::io::Error::other("reset")
    )));
    for error in [
        MessageError::NoSocket,
        MessageError::Empty,
        MessageError::SocketMissing(path.clone()),
        MessageError::NotAccepting(path),
    ] {
        assert!(!may_have_arrived(&error), "{error}");
    }
}
