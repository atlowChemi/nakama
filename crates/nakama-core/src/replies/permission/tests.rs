//! Permission decisions: held, decided, dropped, and ended by what the session did.

use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use nakama_schema::{
    AttentionRequest, AttentionRequested, Decision, EventBody, Message, PermissionDecision,
    PermissionDecisionRequest, QuestionOrigin, RejectReason, ReportingTool, Request, RequestBody,
    ResponseBody, SCHEMA_VERSION, SessionEvent, SessionKey, SessionStarted, Source, Timestamp,
    ToolFinished, ToolOutcome, ToolStarted, TurnFinished, TurnStarted,
};

use super::*;
use crate::reducer::{SessionState, replay};

const DIGEST: &str = "0123456789abcdef0123456789abcdef";

fn key() -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: "session-1".to_owned(),
    }
}

fn at(micros: u64, id: &str, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        timestamp: Timestamp::from_micros(micros),
        session: key(),
        tool: ReportingTool::ClaudeCode,
        pid: None,
        cwd: None,
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn tool_started() -> EventBody {
    EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some("call-1".to_owned()),
        tool_name: "Bash".to_owned(),
        input_digest: Some(DIGEST.to_owned()),
        ..Default::default()
    })
}

fn tool_finished(outcome: ToolOutcome) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: Some("call-1".to_owned()),
        tool_name: "Bash".to_owned(),
        outcome,
        ..Default::default()
    })
}

/// Claude Code's `PermissionRequest`, as the helper maps it: no call id, the input's digest.
fn permission_request() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        input_digest: Some(DIGEST.to_owned()),
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("touch file".to_owned()),
            message: None,
        })
    })
}

/// The `Notification` `permission_prompt` that arrives about 6 s into a hold.
fn reminder() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        reminder: true,
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: None,
            summary: None,
            message: Some("Claude needs your permission to use Bash".to_owned()),
        })
    })
}

fn ask_user_question() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested::new(AttentionRequest::Question {
        origin: QuestionOrigin::AskUserQuestion,
        question: "Which colour?".to_owned(),
        options: ["Red", "Blue", " Green "]
            .into_iter()
            .map(|label| nakama_schema::AttentionOption {
                label: label.to_owned(),
                description: None,
            })
            .collect(),
        multi_select: false,
    }))
}

/// A session mid-turn running `call-1`.
fn before() -> Vec<SessionEvent> {
    vec![
        at(
            10,
            "start",
            EventBody::SessionStarted(SessionStarted::default()),
        ),
        at(20, "prompt", EventBody::TurnStarted(TurnStarted::default())),
        at(30, "pre", tool_started()),
    ]
}

/// The attention event the helper sends with its request.
fn attention() -> SessionEvent {
    at(40, "attention-1", permission_request())
}

fn request_for(event_id: &str) -> Request {
    Request {
        schema_version: SCHEMA_VERSION,
        id: "request-1".to_owned(),
        timeout_ms: 1_000,
        body: RequestBody::PermissionDecision(PermissionDecisionRequest {
            event_id: event_id.to_owned(),
        }),
    }
}

/// The request as the ingest server makes it: `event` committed after [`before`] and reported,
/// then its answer asked for.
fn ask(decisions: &Decisions, event: &SessionEvent) -> ResponseFuture {
    let mut events = before();
    events.push(event.clone());
    decisions.sessions_changed(&[state(&events)]);
    respond(decisions, event)
}

/// Asks for `event`'s answer without reporting its batch first.
fn respond(decisions: &Decisions, event: &SessionEvent) -> ResponseFuture {
    decisions.responder().respond(
        request_for(&event.id),
        vec![Message::SessionEvent(event.clone())],
    )
}

/// Drops `answer` unanswered for `why`, as the ingest server does: the future first, then
/// [`Responder::unanswered`].
fn drop_for(decisions: &Decisions, answer: ResponseFuture, event: &SessionEvent, why: Unanswered) {
    drop(answer);
    decisions
        .responder()
        .unanswered(&request_for(&event.id), why);
}

/// Polls `future` once: its answer if it has one.
fn poll(future: &mut ResponseFuture) -> Option<ResponseBody> {
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(body) => Some(body),
        Poll::Pending => None,
    }
}

fn decided(decision: Decision) -> ResponseBody {
    super::answer(decision)
}

fn state(events: &[SessionEvent]) -> SessionState {
    replay(events).expect("events")
}

/// The session's state with the attention and `more` after it.
fn after(more: impl IntoIterator<Item = SessionEvent>) -> SessionState {
    let mut events = before();
    events.push(attention());
    events.extend(more);
    state(&events)
}

/// Decides `id` as a card for its own wait does: with the wait it was held for, or none.
fn decide(decisions: &Decisions, id: &str, choice: Choice) -> Result<(), DecideError> {
    let wait = decisions
        .pending()
        .into_iter()
        .find(|decision| decision.id == id)
        .map_or(Timestamp::from_micros(0), |decision| decision.wait);
    decisions.decide(id, wait, choice)
}

/// Records every pending set the listener sees.
fn recording(decisions: &Decisions) -> std::sync::Arc<Mutex<Vec<Vec<String>>>> {
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&seen);
    decisions.on_change(move |pending, _| {
        sink.lock()
            .unwrap()
            .push(pending.into_iter().map(|decision| decision.id).collect());
    });
    seen
}

#[test]
fn a_held_request_is_pending_until_the_user_allows_it() {
    let decisions = Decisions::new();
    let seen = recording(&decisions);
    let mut answer = ask(&decisions, &attention());
    assert_eq!(poll(&mut answer), None);
    assert_eq!(
        decisions.pending(),
        vec![PendingDecision {
            id: "attention-1".to_owned(),
            session: key(),
            agent_id: None,
            tool_name: Some("Bash".to_owned()),
            asked: Timestamp::from_micros(40),
            wait: Timestamp::from_micros(40),
            options: Vec::new(),
        }]
    );
    decide(&decisions, "attention-1", Choice::Allow).unwrap();
    assert_eq!(poll(&mut answer), Some(decided(Decision::Allow)));
    assert!(decisions.pending().is_empty());
    drop(answer);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![vec!["attention-1".to_owned()], Vec::new()]
    );
}

#[test]
fn deny_reaches_the_helper() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    decide(&decisions, "attention-1", Choice::Deny).unwrap();
    assert_eq!(poll(&mut answer), Some(decided(Decision::Deny)));
}

#[test]
fn a_request_decided_once_cannot_be_decided_again() {
    let decisions = Decisions::new();
    let _answer = ask(&decisions, &attention());
    decide(&decisions, "attention-1", Choice::Deny).unwrap();
    assert_eq!(
        decide(&decisions, "attention-1", Choice::Allow),
        Err(DecideError::NotPending)
    );
    assert_eq!(
        decide(&decisions, "never-held", Choice::Allow),
        Err(DecideError::NotPending)
    );
}

/// The helper hung up (Claude Code sent it `SIGTERM` when the user answered in the session) or
/// its timeout passed: the ingest server drops the answer, which takes it off offer.
#[test]
fn a_dropped_answer_takes_the_request_off_offer() {
    let decisions = Decisions::new();
    let seen = recording(&decisions);
    let answer = ask(&decisions, &attention());
    drop(answer);
    assert!(decisions.pending().is_empty());
    assert_eq!(
        decide(&decisions, "attention-1", Choice::Allow),
        Err(DecideError::NotPending)
    );
    assert_eq!(
        *seen.lock().unwrap(),
        vec![vec!["attention-1".to_owned()], Vec::new()]
    );
}

/// Answered in the session: the next event shows it, and the helper, if still running, gets
/// `undecided`.
#[test]
fn the_sessions_next_event_ends_a_request_answered_elsewhere() {
    let ends = [
        ("allowed and ran", tool_finished(ToolOutcome::Succeeded)),
        ("denied in the session", tool_finished(ToolOutcome::Failed)),
        (
            "the turn ended",
            EventBody::TurnFinished(TurnFinished::default()),
        ),
        (
            "a new prompt",
            EventBody::TurnStarted(TurnStarted::default()),
        ),
    ];
    for (case, body) in ends {
        let decisions = Decisions::new();
        let mut answer = ask(&decisions, &attention());
        decisions.sessions_changed(&[after([])]);
        assert_eq!(poll(&mut answer), None, "{case}: still waiting");
        decisions.sessions_changed(&[after([at(50, "next", body)])]);
        assert_eq!(
            poll(&mut answer),
            Some(decided(Decision::Undecided)),
            "{case}"
        );
        assert!(decisions.pending().is_empty(), "{case}");
    }
}

/// The `permission_prompt` reminder about 6 s into a hold joins the same wait: no second
/// attention, and the request stays on offer.
#[test]
fn the_reminder_keeps_the_request_on_offer() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    let reminded = after([at(6_000_040, "reminder", reminder())]);
    assert_eq!(reminded.attentions().len(), 1);
    decisions.sessions_changed(&[reminded]);
    assert_eq!(poll(&mut answer), None);
    assert_eq!(decisions.pending().len(), 1);
}

/// Another session's events leave it alone.
#[test]
fn other_sessions_do_not_end_it() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    let mut other: Vec<SessionEvent> = before();
    for event in &mut other {
        event.session.id = "session-2".to_owned();
    }
    decisions.sessions_changed(&[state(&other)]);
    assert_eq!(poll(&mut answer), None);
}

#[test]
fn a_deleted_session_ends_it() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    decisions.sessions_removed(&[key()]);
    assert_eq!(poll(&mut answer), Some(decided(Decision::Undecided)));
    assert!(decisions.pending().is_empty());
}

/// Only Claude Code's own questions are held (Q84): end-of-turn questions, MCP forms and
/// reminders are answered at once.
#[test]
fn end_of_turn_questions_forms_and_reminders_are_never_held() {
    let question = |origin| {
        EventBody::AttentionRequested(AttentionRequested::new(AttentionRequest::Question {
            origin,
            question: "Go on?".to_owned(),
            options: Vec::new(),
            multi_select: false,
        }))
    };
    for (case, body) in [
        ("end of turn", question(QuestionOrigin::EndOfTurn)),
        ("MCP form", question(QuestionOrigin::McpElicitation)),
        ("reminder", reminder()),
    ] {
        let decisions = Decisions::new();
        let mut answer = ask(&decisions, &at(40, "q", body));
        assert_eq!(
            poll(&mut answer),
            Some(decided(Decision::Undecided)),
            "{case}"
        );
        assert!(decisions.pending().is_empty(), "{case}");
    }
}

/// Q84: an `AskUserQuestion` call is held, and answered with an option only.
#[test]
fn a_held_question_takes_an_option_and_a_permission_does_not() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &at(40, "q", ask_user_question()));
    assert_eq!(poll(&mut answer), None);
    let [pending] = decisions.pending().try_into().unwrap();
    assert!(pending.is_question());
    assert_eq!(pending.tool_name.as_deref(), Some(ASK_USER_QUESTION));
    // Its labels as the agent wrote them, untrimmed.
    assert_eq!(pending.options, ["Red", "Blue", " Green "]);
    // Only one of its own labels, exactly: not a permission's choice, an unknown label, or a
    // label trimmed.
    for choice in [
        Choice::Allow,
        Choice::Deny,
        Choice::Answer("Purple".to_owned()),
        Choice::Answer("Green".to_owned()),
    ] {
        assert_eq!(
            decide(&decisions, "q", choice.clone()),
            Err(DecideError::Mismatch),
            "{choice:?}"
        );
    }
    assert_eq!(poll(&mut answer), None);
    decide(&decisions, "q", Choice::Answer("Blue".to_owned())).unwrap();
    assert_eq!(
        poll(&mut answer),
        Some(decided(Decision::Answer {
            option: "Blue".to_owned()
        }))
    );

    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    assert_eq!(
        decide(&decisions, "attention-1", Choice::Answer("Blue".to_owned())),
        Err(DecideError::Mismatch)
    );
    assert_eq!(poll(&mut answer), None);
    assert_eq!(decisions.pending().len(), 1);
}

/// "Other" (the user's decision): a held question also takes the user's own words, sent as
/// typed. A picked option must still be one the question offers; blank or too long words, and
/// words for a permission, are refused, and the request stays on offer.
#[test]
fn a_held_question_takes_other_words_as_typed() {
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &at(40, "q", ask_user_question()));
    for (choice, error) in [
        (Choice::Answer("Purple".to_owned()), DecideError::Mismatch),
        (Choice::Other(String::new()), DecideError::Empty),
        (Choice::Other(" \n\t ".to_owned()), DecideError::Empty),
        // Blank as the webview sees it too (`\s` with U+0085).
        (
            Choice::Other("\u{85}\u{feff}".to_owned()),
            DecideError::Empty,
        ),
        (
            Choice::Other("x".repeat(MAX_CHARS + 1)),
            DecideError::TooLong,
        ),
    ] {
        assert_eq!(
            decide(&decisions, "q", choice.clone()),
            Err(error),
            "{choice:?}"
        );
    }
    assert_eq!(poll(&mut answer), None);
    assert_eq!(decisions.pending().len(), 1);

    decide(
        &decisions,
        "q",
        Choice::Other(" Teal, please \n".to_owned()),
    )
    .unwrap();
    assert_eq!(
        poll(&mut answer),
        Some(decided(Decision::Other {
            text: " Teal, please \n".to_owned()
        }))
    );
    let [decided] = decisions.decided().try_into().unwrap();
    assert_eq!(decided.choice, Choice::Other(" Teal, please \n".to_owned()));

    // At the cap is fine.
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &at(40, "q", ask_user_question()));
    decide(&decisions, "q", Choice::Other("x".repeat(MAX_CHARS))).unwrap();
    assert!(matches!(
        poll(&mut answer),
        Some(ResponseBody::PermissionDecision(PermissionDecision {
            decision: Decision::Other { .. }
        }))
    ));

    // A permission takes no words.
    let decisions = Decisions::new();
    let mut answer = ask(&decisions, &attention());
    assert_eq!(
        decide(&decisions, "attention-1", Choice::Other("yes".to_owned())),
        Err(DecideError::Mismatch)
    );
    assert_eq!(poll(&mut answer), None);
}

/// An `AskUserQuestion` call's events as the helper maps them: `PreToolUse` names the call, and
/// its `PermissionRequest` (held) joins that attention by the input's digest (HKH-P1b).
fn question_events() -> Vec<SessionEvent> {
    let named = match ask_user_question() {
        EventBody::AttentionRequested(body) => EventBody::AttentionRequested(AttentionRequested {
            tool_use_id: Some("call-q".to_owned()),
            input_digest: Some(DIGEST.to_owned()),
            ..body
        }),
        _ => unreachable!(),
    };
    vec![
        at(
            10,
            "start",
            EventBody::SessionStarted(SessionStarted::default()),
        ),
        at(20, "prompt", EventBody::TurnStarted(TurnStarted::default())),
        at(30, "pre-q", named),
        held_question(),
    ]
}

/// The held `PermissionRequest` of [`question_events`].
fn held_question() -> SessionEvent {
    match ask_user_question() {
        EventBody::AttentionRequested(body) => at(
            40,
            "q",
            EventBody::AttentionRequested(AttentionRequested {
                input_digest: Some(DIGEST.to_owned()),
                ..body
            }),
        ),
        _ => unreachable!(),
    }
}

/// Probe Q-8: a question answered in the terminal does not end its hook (no hang-up, no
/// signal), so the session's next event must. `PostToolUse` (or a failure, the turn ending, a
/// new prompt) takes the held question off offer: the helper gets `undecided` and prints no
/// decision, Nakama writes nothing of its own, and a late answer from Nakama is refused.
#[test]
fn a_question_answered_in_the_terminal_is_no_longer_held() {
    let finished = |outcome| {
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some("call-q".to_owned()),
            tool_name: ASK_USER_QUESTION.to_owned(),
            outcome,
            ..Default::default()
        })
    };
    let ends = [
        ("PostToolUse", finished(ToolOutcome::Succeeded)),
        ("PostToolUseFailure", finished(ToolOutcome::Failed)),
        ("Stop", EventBody::TurnFinished(TurnFinished::default())),
        (
            "UserPromptSubmit",
            EventBody::TurnStarted(TurnStarted::default()),
        ),
    ];
    for (case, body) in ends {
        let decisions = Decisions::new();
        let written = writing(&decisions);
        decisions.sessions_changed(&[state(&question_events())]);
        let mut answer = respond(&decisions, &held_question());
        assert_eq!(poll(&mut answer), None, "{case}: held");
        assert_eq!(decisions.pending().len(), 1, "{case}");

        let mut events = question_events();
        events.push(at(6_000_000, "next", body));
        let moved_on = state(&events);
        assert!(moved_on.attentions().is_empty(), "{case}: the card closes");
        decisions.sessions_changed(&[moved_on]);
        assert_eq!(
            poll(&mut answer),
            Some(decided(Decision::Undecided)),
            "{case}"
        );
        assert!(decisions.pending().is_empty(), "{case}");
        assert_eq!(
            decide(&decisions, "q", Choice::Answer("Blue".to_owned())),
            Err(DecideError::NotPending),
            "{case}: a late answer"
        );
        assert!(decisions.decided().is_empty(), "{case}");
        assert!(resolved(&written).is_empty(), "{case}");
    }
}

#[test]
fn a_request_without_its_attention_is_rejected() {
    let decisions = Decisions::new();
    let event = attention();
    let mut answer = decisions.responder().respond(
        request_for("another-event"),
        vec![Message::SessionEvent(event.clone())],
    );
    let Some(ResponseBody::Rejected(rejection)) = poll(&mut answer) else {
        panic!("not rejected");
    };
    assert_eq!(rejection.reason, RejectReason::Invalid);
    let not_attention = at(
        40,
        "start",
        EventBody::SessionStarted(SessionStarted::default()),
    );
    let mut answer = respond(&decisions, &not_attention);
    assert!(matches!(poll(&mut answer), Some(ResponseBody::Rejected(_))));
    assert!(decisions.pending().is_empty());
}

/// The same attention sent again replaces the older wait; dropping the older answer later does
/// not take the newer one off offer.
#[test]
fn the_same_attention_twice_keeps_only_the_newer_wait() {
    let decisions = Decisions::new();
    let mut older = ask(&decisions, &attention());
    let mut newer = ask(&decisions, &attention());
    assert_eq!(poll(&mut older), Some(decided(Decision::Undecided)));
    drop(older);
    assert_eq!(decisions.pending().len(), 1);
    decide(&decisions, "attention-1", Choice::Allow).unwrap();
    assert_eq!(poll(&mut newer), Some(decided(Decision::Allow)));
}

/// Another connection's batch closed the wait between the attention's batch and its request:
/// answered at once, never offered.
#[test]
fn a_wait_closed_before_its_request_is_not_held() {
    let decisions = Decisions::new();
    let seen = recording(&decisions);
    decisions.sessions_changed(&[after([])]);
    decisions.sessions_changed(&[after([at(
        50,
        "post",
        tool_finished(ToolOutcome::Succeeded),
    )])]);
    let mut answer = respond(&decisions, &attention());
    assert_eq!(poll(&mut answer), Some(decided(Decision::Undecided)));
    assert!(decisions.pending().is_empty());
    assert!(seen.lock().unwrap().is_empty());
}

/// A session never reported (the ignore list hides it) or deleted has no waits: its requests
/// are answered at once.
#[test]
fn a_session_without_waits_is_not_held() {
    let decisions = Decisions::new();
    let mut answer = respond(&decisions, &attention());
    assert_eq!(poll(&mut answer), Some(decided(Decision::Undecided)));
    decisions.sessions_changed(&[after([])]);
    decisions.sessions_removed(&[key()]);
    let mut answer = respond(&decisions, &attention());
    assert_eq!(poll(&mut answer), Some(decided(Decision::Undecided)));
    assert!(decisions.pending().is_empty());
}

/// A newer wait of the same agent closes an older request's: the newer request is held, a
/// request older than the open wait is not.
#[test]
fn only_the_current_wait_is_held() {
    let decisions = Decisions::new();
    decisions.sessions_changed(&[after([])]);
    let mut current = respond(&decisions, &attention());
    assert_eq!(poll(&mut current), None);
    let mut older = respond(&decisions, &at(35, "attention-0", permission_request()));
    assert_eq!(poll(&mut older), Some(decided(Decision::Undecided)));
    assert_eq!(decisions.pending().len(), 1);
}

/// A card for an older wait goes stale when the agent asks again: its decision names its own
/// wait, so it never answers the newer request, which only its own wait's decision does.
#[test]
fn a_decision_for_an_older_wait_does_not_answer_the_next_request() {
    let decisions = Decisions::new();
    let _first = ask(&decisions, &attention());
    // Answered in the terminal, and the agent asks for another command: a wait of its own.
    let mut next = at(60, "attention-2", permission_request());
    if let EventBody::AttentionRequested(body) = &mut next.body {
        body.input_digest = Some("fedcba9876543210fedcba9876543210".to_owned());
    }
    decisions.sessions_changed(&[after([next.clone()])]);
    let mut answer = respond(&decisions, &next);
    let pending = decisions.pending();
    assert_eq!(
        pending
            .iter()
            .map(|d| (d.id.as_str(), d.wait))
            .collect::<Vec<_>>(),
        vec![("attention-2", Timestamp::from_micros(60))]
    );
    assert_eq!(
        decisions.decide("attention-2", Timestamp::from_micros(40), Choice::Allow),
        Err(DecideError::NotPending)
    );
    assert_eq!(poll(&mut answer), None);
    assert_eq!(decisions.pending().len(), 1);
    decisions
        .decide("attention-2", Timestamp::from_micros(60), Choice::Deny)
        .unwrap();
    assert_eq!(poll(&mut answer), Some(decided(Decision::Deny)));
}

/// Quitting answers every held request at once.
#[test]
fn end_all_answers_every_held_request() {
    let decisions = Decisions::new();
    let seen = recording(&decisions);
    let mut answer = ask(&decisions, &attention());
    decisions.end_all();
    assert_eq!(poll(&mut answer), Some(decided(Decision::Undecided)));
    assert!(decisions.pending().is_empty());
    drop(answer);
    decisions.end_all();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![vec!["attention-1".to_owned()], Vec::new()]
    );
}

/// Changes on several threads at once: the listener's last report is the set as it ends, so the
/// webview never keeps a stale list.
#[test]
fn the_last_report_is_the_current_set() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 200;
    for _ in 0..ROUNDS {
        let decisions = Decisions::new();
        let seen = recording(&decisions);
        let sessions: Vec<SessionState> = (0..THREADS)
            .map(|thread| {
                let mut events = before();
                events.push(attention());
                for event in &mut events {
                    event.session.id = format!("session-{thread}");
                }
                state(&events)
            })
            .collect();
        decisions.sessions_changed(&sessions);
        let answers: Vec<ResponseFuture> = std::thread::scope(|scope| {
            let handles: Vec<_> = sessions
                .iter()
                .map(|session| {
                    let decisions = decisions.clone();
                    scope.spawn(move || {
                        let mut event = attention();
                        event.session = session.key().clone();
                        event.id = format!("attention-{}", session.key().id);
                        let answer = respond(&decisions, &event);
                        // Every other thread ends its request again.
                        if session.key().id.ends_with(['0', '2', '4', '6']) {
                            decide(&decisions, &event.id, Choice::Deny).unwrap();
                        }
                        answer
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        });
        let last = seen.lock().unwrap().last().cloned().unwrap();
        let now: Vec<String> = decisions.pending().into_iter().map(|d| d.id).collect();
        assert_eq!(last, now);
        assert_eq!(now.len(), THREADS / 2);
        drop(answers);
    }
}

/// Records every event [`Decisions`] writes of its own.
fn writing(decisions: &Decisions) -> std::sync::Arc<Mutex<Vec<SessionEvent>>> {
    let written = std::sync::Arc::new(Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&written);
    decisions.write_resolutions(move |event| sink.lock().unwrap().push(event));
    written
}

/// The call each written event resolves, by event id.
fn resolved(written: &Mutex<Vec<SessionEvent>>) -> Vec<(String, Option<String>)> {
    written
        .lock()
        .unwrap()
        .iter()
        .map(|event| match &event.body {
            EventBody::AttentionResolved(body) => {
                assert!(!body.no_reminder);
                assert_eq!(event.session, key());
                assert_eq!(event.tool, ReportingTool::ClaudeCode);
                assert!(event.timestamp > Timestamp::from_micros(40));
                (event.id.clone(), body.tool_use_id.clone())
            }
            other => panic!("not a resolution: {other:?}"),
        })
        .collect()
}

/// RPL-2 (FR-4, FR-5): a decision in Nakama closes the session's wait at once, and so does the
/// helper hanging up because the user answered in the session (AC-7).
#[test]
fn a_decision_or_a_hang_up_resolves_the_wait_of_the_call() {
    let want = vec![(
        "nakama-resolved-attention-1".to_owned(),
        Some("call-1".to_owned()),
    )];
    for choice in [Choice::Allow, Choice::Deny] {
        let decisions = Decisions::new();
        let written = writing(&decisions);
        let _answer = ask(&decisions, &attention());
        assert!(resolved(&written).is_empty());
        decide(&decisions, "attention-1", choice.clone()).unwrap();
        assert_eq!(resolved(&written), want, "{choice:?}");
    }

    let decisions = Decisions::new();
    let written = writing(&decisions);
    let answer = ask(&decisions, &attention());
    drop_for(&decisions, answer, &attention(), Unanswered::HungUp);
    assert_eq!(resolved(&written), want, "hung up");

    // What the reducer makes of it: the wait closes, and the call runs on.
    let mut events = before();
    events.push(attention());
    events.extend(written.lock().unwrap().iter().cloned());
    let state = state(&events);
    assert!(state.attentions().is_empty());
    assert_eq!(state.status(), crate::reducer::Status::Working);
}

/// No resolution when the session moved on by itself, when the request was answered and then
/// its future dropped, or when the wait is not tied to its call.
#[test]
fn only_an_answered_wait_of_a_known_call_is_resolved() {
    let decisions = Decisions::new();
    let written = writing(&decisions);
    let answer = ask(&decisions, &attention());
    decisions.sessions_changed(&[after([at(
        50,
        "done",
        tool_finished(ToolOutcome::Succeeded),
    )])]);
    drop(answer);
    assert!(resolved(&written).is_empty(), "the session moved on");

    let answer = ask(&decisions, &attention());
    decide(&decisions, "attention-1", Choice::Allow).unwrap();
    drop_for(&decisions, answer, &attention(), Unanswered::HungUp);
    assert_eq!(resolved(&written).len(), 1, "decided once, dropped after");

    // No `tool.started` for the call yet: the wait is not tied to it.
    let decisions = Decisions::new();
    let written = writing(&decisions);
    let mut events = before();
    events.truncate(2);
    events.push(attention());
    decisions.sessions_changed(&[state(&events)]);
    let _answer = respond(&decisions, &attention());
    decide(&decisions, "attention-1", Choice::Allow).unwrap();
    assert!(resolved(&written).is_empty(), "no call");
}

/// A request that timed out, or that the producer broke the protocol on, may still be asked in
/// the session: no resolution, though it leaves the offer (Q82).
#[test]
fn a_timed_out_hold_resolves_nothing() {
    for why in [Unanswered::TimedOut, Unanswered::Pipelined] {
        let decisions = Decisions::new();
        let written = writing(&decisions);
        let answer = ask(&decisions, &attention());
        drop_for(&decisions, answer, &attention(), why);
        assert!(decisions.pending().is_empty(), "{why:?}");
        assert!(resolved(&written).is_empty(), "{why:?}");
        // Told twice, or about a request it never held: nothing.
        decisions
            .responder()
            .unanswered(&request_for("attention-1"), Unanswered::HungUp);
        decisions
            .responder()
            .unanswered(&request_for("nothing"), Unanswered::HungUp);
        assert!(resolved(&written).is_empty(), "{why:?}");
    }

    // A dropped future the server never explains (it stopped) resolves nothing either.
    let decisions = Decisions::new();
    let written = writing(&decisions);
    drop(ask(&decisions, &attention()));
    assert!(decisions.pending().is_empty());
    assert!(resolved(&written).is_empty());
}

/// RPL-2: what was decided here is remembered, newest last, and reported with the pending set,
/// so every window shows it. A deleted session's decisions are forgotten.
#[test]
fn decisions_are_remembered_and_reported() {
    let decisions = Decisions::new();
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&seen);
    decisions.on_change(move |_, decided: Vec<DecidedRequest>| {
        sink.lock().unwrap().push(
            decided
                .into_iter()
                .map(|decided| (decided.request.id, decided.choice))
                .collect::<Vec<_>>(),
        );
    });
    let _answer = ask(&decisions, &attention());
    decide(&decisions, "attention-1", Choice::Deny).unwrap();
    let want = vec![("attention-1".to_owned(), Choice::Deny)];
    assert_eq!(seen.lock().unwrap().last(), Some(&want));
    assert_eq!(
        decisions
            .decided()
            .into_iter()
            .map(|decided| (decided.request.id, decided.choice))
            .collect::<Vec<_>>(),
        want
    );
    assert_eq!(decisions.decided()[0].request.session, key());

    decisions.sessions_removed(&[key()]);
    assert!(decisions.decided().is_empty());
}

/// Only the last [`DECIDED_KEPT`] decisions are kept.
#[test]
fn only_the_last_decisions_are_kept() {
    let decisions = Decisions::new();
    for index in 0..=DECIDED_KEPT {
        let mut event = attention();
        event.id = format!("attention-{index}");
        let _answer = ask(&decisions, &event);
        decide(&decisions, &event.id, Choice::Allow).unwrap();
    }
    let decided = decisions.decided();
    assert_eq!(decided.len(), DECIDED_KEPT);
    assert_eq!(decided[0].request.id, "attention-1");
    assert_eq!(
        decided.last().map(|decided| decided.request.id.as_str()),
        Some(format!("attention-{DECIDED_KEPT}").as_str())
    );
}
