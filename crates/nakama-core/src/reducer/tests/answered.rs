//! Permissions answered without a hook (HKH-9): Nakama's own `attention.resolved` with
//! `no_reminder` closes a permission's wait only while no reminder joined it, in any arrival
//! order.

use nakama_schema::{
    AttentionRequest, AttentionRequested, AttentionResolved, EventBody, QuestionOrigin,
    SessionEvent, ToolFinished, ToolStarted,
};

use super::{at, every_order, permission, prompt, question, run, turn_finished};
use crate::reducer::{SessionState, Status, UnremindedPermission};

const PROMPT: &str = "prompt-1";
const DIGEST: &str = "0123456789abcdef0123456789abcdef";

fn started(id: &str, agent: Option<&str>) -> EventBody {
    EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        prompt_id: Some(PROMPT.to_owned()),
        agent_id: agent.map(str::to_owned),
        input_digest: Some(DIGEST.to_owned()),
        ..ToolStarted::default()
    })
}

fn finished(id: &str) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        ..ToolFinished::default()
    })
}

/// `PermissionRequest`: it cannot name its call.
fn asks(agent: Option<&str>) -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        agent_id: agent.map(str::to_owned),
        input_digest: Some(DIGEST.to_owned()),
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("sleep 30".to_owned()),
            message: None,
        })
    })
}

/// `Notification` (`permission_prompt`), 6 s after the request while the prompt is open.
fn reminder() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        reminder: true,
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: None,
            summary: None,
            message: Some("Claude needs your permission to use Bash".to_owned()),
        })
    })
}

/// Nakama's own resolution of call `id`'s permission: no reminder came.
fn no_reminder(id: Option<&str>) -> EventBody {
    EventBody::AttentionResolved(AttentionResolved {
        tool_use_id: id.map(str::to_owned),
        no_reminder: true,
        ..AttentionResolved::default()
    })
}

/// A prompt, a long command asking for permission at 1 s.
fn long_command() -> Vec<SessionEvent> {
    vec![
        at(0, prompt()),
        at(1_000_000, started("c", None)),
        at(1_000_100, asks(None)),
    ]
}

fn statuses_in_every_order(name: &str, events: &[SessionEvent], status: Status) {
    for order in every_order(events) {
        assert_eq!(run(&order).status(), status, "{name}: {order:#?}");
    }
}

fn unreminded(state: &SessionState) -> Vec<UnremindedPermission> {
    state.unreminded_permissions()
}

#[test]
fn an_allowed_long_command_is_working_once_answered() {
    let asked = long_command();
    let state = run(&asked);
    assert_eq!(state.status(), Status::NeedsYou);
    assert_eq!(
        unreminded(&state),
        [UnremindedPermission {
            tool_use_id: "c".to_owned(),
            agent_id: None,
            asked: nakama_schema::Timestamp::from_micros(1_000_100),
        }]
    );

    let mut answered = asked.clone();
    answered.push(at(9_000_100, no_reminder(Some("c"))));
    statuses_in_every_order("answered", &answered, Status::Working);
    assert!(unreminded(&run(&answered)).is_empty());

    // The command finishes later; the turn ends.
    answered.extend([
        at(31_000_000, finished("c")),
        at(32_000_000, turn_finished()),
    ]);
    assert_eq!(run(&answered).status(), Status::Idle);
}

#[test]
fn a_reminder_keeps_the_prompt_open_in_any_arrival_order() {
    let mut events = long_command();
    events.push(at(7_100_000, reminder()));
    let state = run(&events);
    assert_eq!(state.status(), Status::NeedsYou);
    assert!(
        unreminded(&state).is_empty(),
        "a reminded wait is never answered"
    );

    // A synthetic answer written before the reminder arrived (it came late) does not close it.
    events.push(at(9_000_100, no_reminder(Some("c"))));
    statuses_in_every_order("late reminder", &events, Status::NeedsYou);
    let state = run(&events);
    assert_eq!(state.attention().unwrap().tool_use_id.as_deref(), Some("c"));

    // A reminder stamped after the answer's time (its helper started late) still keeps it open.
    let mut late = long_command();
    late.extend([
        at(9_000_100, no_reminder(Some("c"))),
        at(9_500_000, reminder()),
    ]);
    statuses_in_every_order("reminder after the answer", &late, Status::NeedsYou);
}

#[test]
fn a_denied_prompt_is_closed_by_the_answer() {
    // Deny fires no hook (HKH-P1): the turn just stops. The answer closes the wait.
    let mut events = long_command();
    events.push(at(9_000_100, no_reminder(Some("c"))));
    let state = run(&events);
    assert_ne!(state.status(), Status::NeedsYou);
    // The next prompt would have closed it anyway.
    events.push(at(20_000_000, prompt()));
    assert_eq!(run(&events).status(), Status::Working);
}

#[test]
fn an_answer_names_its_call_and_nothing_else() {
    // Without a call it settles nothing; for another call it settles nothing.
    for answer in [no_reminder(None), no_reminder(Some("other"))] {
        let mut events = long_command();
        events.push(at(9_000_100, answer));
        assert_eq!(run(&events).status(), Status::NeedsYou);
    }
}

#[test]
fn only_permissions_from_permission_request_are_unreminded() {
    // `AskUserQuestion`: its `PreToolUse` question and its `PermissionRequest` join one wait.
    let EventBody::AttentionRequested(mut asked) =
        question(QuestionOrigin::AskUserQuestion, Some("q"))
    else {
        unreachable!();
    };
    asked.prompt_id = Some(PROMPT.to_owned());
    asked.input_digest = Some(DIGEST.to_owned());
    let mut from_permission_request = asked.clone();
    from_permission_request.tool_use_id = None;
    let state = run(&[
        at(0, prompt()),
        at(10, EventBody::AttentionRequested(asked)),
        at(12, EventBody::AttentionRequested(from_permission_request)),
    ]);
    assert_eq!(state.status(), Status::NeedsYou);
    assert!(unreminded(&state).is_empty(), "a question");

    // A permission that names its call came from another producer, not `PermissionRequest`:
    // nothing says a reminder would follow.
    let state = run(&[
        at(0, prompt()),
        at(5, started("c", None)),
        at(10, permission(Some("c"))),
    ]);
    assert_eq!(state.status(), Status::NeedsYou);
    assert!(unreminded(&state).is_empty(), "names its call");

    // A permission with no call found (its `PreToolUse` lost): nothing to answer.
    let state = run(&[at(0, prompt()), at(10, asks(None))]);
    assert_eq!(state.status(), Status::NeedsYou);
    assert!(unreminded(&state).is_empty(), "no call");

    // A sub-agent's permission is answered like the main agent's.
    let state = run(&[
        at(0, prompt()),
        at(5, started("s", Some("agent-1"))),
        at(10, asks(Some("agent-1"))),
    ]);
    assert_eq!(unreminded(&state)[0].agent_id.as_deref(), Some("agent-1"));
}

#[test]
fn the_answer_is_kept_in_the_stored_state_whatever_the_order() {
    let mut events = long_command();
    events.extend([
        at(7_100_000, reminder()),
        at(9_000_100, no_reminder(Some("c"))),
    ]);
    let stored = |order: &[SessionEvent]| {
        let mut value = serde_json::to_value(run(order)).unwrap();
        value["status_since"] = serde_json::Value::Null;
        value
    };
    let in_order = stored(&events);
    for order in every_order(&events) {
        assert_eq!(stored(&order), in_order, "{order:#?}");
    }
}
