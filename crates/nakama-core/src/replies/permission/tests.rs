//! Permission decisions: held, decided, dropped, and ended by what the session did.

use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use nakama_schema::{
    AttentionRequest, AttentionRequested, Decision, EventBody, Message, PermissionDecisionRequest,
    QuestionOrigin, RejectReason, ReportingTool, Request, RequestBody, ResponseBody,
    SCHEMA_VERSION, SessionEvent, SessionKey, SessionStarted, Source, Timestamp, ToolFinished,
    ToolOutcome, ToolStarted, TurnFinished, TurnStarted,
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
        options: Vec::new(),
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

/// Records every pending set the listener sees.
fn recording(decisions: &Decisions) -> std::sync::Arc<Mutex<Vec<Vec<String>>>> {
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&seen);
    decisions.on_change(move |pending| {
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
        }]
    );
    decisions.decide("attention-1", Choice::Allow).unwrap();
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
    decisions.decide("attention-1", Choice::Deny).unwrap();
    assert_eq!(poll(&mut answer), Some(decided(Decision::Deny)));
}

#[test]
fn a_request_decided_once_cannot_be_decided_again() {
    let decisions = Decisions::new();
    let _answer = ask(&decisions, &attention());
    decisions.decide("attention-1", Choice::Deny).unwrap();
    assert_eq!(
        decisions.decide("attention-1", Choice::Allow),
        Err(DecideError::NotPending)
    );
    assert_eq!(
        decisions.decide("never-held", Choice::Allow),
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
        decisions.decide("attention-1", Choice::Allow),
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

/// Questions are not permissions (HKH-3): answered at once, never held.
#[test]
fn questions_and_reminders_are_never_held() {
    for (case, body) in [
        ("AskUserQuestion", ask_user_question()),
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
    decisions.decide("attention-1", Choice::Allow).unwrap();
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
                            decisions.decide(&event.id, Choice::Deny).unwrap();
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
