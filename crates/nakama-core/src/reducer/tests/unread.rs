//! Unread (PRD 03 FR-18b, spec questions Q29 and Q52): an Idle session whose agent posted a
//! message the user has not seen.

use nakama_schema::{
    EventBody, SessionEvent, SessionUpdated, SubagentActivity, SubagentState, Timestamp,
    ToolStarted, TurnFinished, TurnStarted,
};

use super::{
    at, end_of_turn_question, every_order, permission, prompt, run, session_ended, session_started,
    tool_finished, tool_started, turn_failed, turn_finished,
};
use crate::reducer::{SessionState, Status, reduce};

fn finished_with(message: Option<&str>) -> EventBody {
    EventBody::TurnFinished(TurnFinished {
        last_message_preview: message.map(str::to_owned),
        ..TurnFinished::default()
    })
}

/// Claude Code's own prompt reporting finished background work (Q48).
fn task_notification() -> EventBody {
    EventBody::TurnStarted(TurnStarted {
        task_notification: true,
        ..TurnStarted::default()
    })
}

/// A session that started, ran one turn and finished it with a message at 40.
fn finished_turn() -> Vec<SessionEvent> {
    vec![
        at(10, session_started()),
        at(20, prompt()),
        at(30, tool_started(Some("a"))),
        at(35, tool_finished(Some("a"))),
        at(40, turn_finished()),
    ]
}

/// A sub-agent's call at `micros`, and its permission request right after.
fn subagent_permission(agent: &str, id: &str, micros: u64) -> [SessionEvent; 2] {
    let agent = Some(agent.to_owned());
    let started = EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        agent_id: agent.clone(),
        ..ToolStarted::default()
    });
    let EventBody::AttentionRequested(mut asks) = permission(Some(id)) else {
        unreachable!("a permission request");
    };
    asks.agent_id = agent;
    [
        at(micros, started),
        at(micros + 1, EventBody::AttentionRequested(asks)),
    ]
}

fn seen(mut state: SessionState, micros: u64) -> SessionState {
    state.mark_seen(Timestamp::from_micros(micros));
    state
}

#[test]
fn a_turn_that_finished_with_a_message_is_unread() {
    let state = run(&finished_turn());
    assert_eq!(state.status(), Status::Idle);
    assert!(state.unread());
    assert_eq!(state.last_message_at(), Some(Timestamp::from_micros(40)));
    assert_eq!(state.seen_at(), None);
}

#[test]
fn a_turn_that_finished_without_a_message_is_not_unread() {
    for message in [None, Some(""), Some("  \n")] {
        let state = run(&[
            at(10, session_started()),
            at(20, prompt()),
            at(30, finished_with(message)),
        ]);
        assert_eq!(state.status(), Status::Idle);
        assert!(!state.unread(), "{message:?}");
        assert_eq!(state.last_message_at(), None, "{message:?}");
    }
    // A failed turn leaves an error marker, not a message.
    let failed = run(&[at(10, prompt()), at(20, turn_failed())]);
    assert!(!failed.unread());
}

#[test]
fn seeing_the_session_after_the_message_clears_it() {
    let state = run(&finished_turn());
    assert!(
        !seen(state.clone(), 40).unread(),
        "seen in the same microsecond"
    );
    assert!(!seen(state.clone(), 50).unread());
    // Seen before the message came: still unread.
    let early = seen(state, 39);
    assert!(early.unread());
    assert_eq!(early.seen_at(), Some(Timestamp::from_micros(39)));
}

#[test]
fn seen_only_moves_forward() {
    let mut state = run(&finished_turn());
    assert!(state.mark_seen(Timestamp::from_micros(50)));
    assert!(!state.mark_seen(Timestamp::from_micros(50)), "same time");
    assert!(!state.mark_seen(Timestamp::from_micros(45)), "earlier");
    assert_eq!(state.seen_at(), Some(Timestamp::from_micros(50)));
    assert!(!state.unread());
}

#[test]
fn a_newer_message_after_seeing_is_unread_again() {
    let state = seen(run(&finished_turn()), 50);
    let state = reduce(Some(state), &at(60, prompt()));
    assert!(!state.unread());
    let state = reduce(Some(state), &at(70, turn_finished()));
    assert!(state.unread());
    assert_eq!(state.last_message_at(), Some(Timestamp::from_micros(70)));
}

#[test]
fn a_new_prompt_clears_it() {
    let mut events = finished_turn();
    events.push(at(50, prompt()));
    let working = run(&events);
    assert_eq!(working.status(), Status::Working);
    assert!(!working.unread());

    // The prompt's turn ends without a message (an interrupted turn, then a failure): the older
    // message was answered by the prompt, so it stays read.
    events.push(at(60, finished_with(None)));
    let idle = run(&events);
    assert_eq!(idle.status(), Status::Idle);
    assert!(!idle.unread());
    events.push(at(70, turn_failed()));
    assert!(!run(&events).unread());
}

#[test]
fn a_task_notification_turn_is_not_the_users_prompt() {
    // Claude Code reports finished background work in a turn of its own (Q48). While it runs the
    // session is Working, so not Unread; when it ends without a message of its own, the message
    // before it is still unseen (Q52).
    let mut events = finished_turn();
    events.push(at(50, task_notification()));
    assert!(!run(&events).unread());
    events.push(at(60, finished_with(None)));
    let state = run(&events);
    assert_eq!(state.status(), Status::Idle);
    assert!(state.unread());
    assert_eq!(state.last_message_at(), Some(Timestamp::from_micros(40)));

    // It fails: Idle with an error marker, and the message is still unseen.
    let mut events = finished_turn();
    events.extend([at(50, task_notification()), at(60, turn_failed())]);
    let state = run(&events);
    assert!(state.error().is_some());
    assert!(state.unread());

    // Its own message is newer.
    let mut events = finished_turn();
    events.extend([at(50, task_notification()), at(60, turn_finished())]);
    let state = run(&events);
    assert!(state.unread());
    assert_eq!(state.last_message_at(), Some(Timestamp::from_micros(60)));
}

#[test]
fn never_unread_while_it_needs_you() {
    // The turn ends with a question (Desktop's end-of-turn question): Needs you.
    let asked = run(&[
        at(10, prompt()),
        at(20, tool_started(Some("wrap"))),
        at(21, end_of_turn_question()),
        at(22, tool_finished(Some("wrap"))),
        at(30, turn_finished()),
    ]);
    assert_eq!(asked.status(), Status::NeedsYou);
    assert!(!asked.unread());

    // A background sub-agent asks for permission after the main turn ended with a message.
    let mut events = finished_turn();
    events.extend(subagent_permission("agent-1", "call-9", 50));
    let waiting = run(&events);
    assert_eq!(waiting.status(), Status::NeedsYou);
    assert!(!waiting.unread());
    // It stops: Idle, and the message is still unseen.
    events.push(at(
        60,
        EventBody::SessionUpdated(SessionUpdated {
            subagent: Some(SubagentActivity {
                agent_id: "agent-1".to_owned(),
                agent_type: None,
                state: SubagentState::Stopped,
            }),
            ..SessionUpdated::default()
        }),
    ));
    // Its work after the turn ended reads as Working (Q48) until Claude Code reports it in a
    // turn of its own; that one ends with no message of its own, and the message before is
    // still unseen.
    let stopped = run(&events);
    assert_eq!(stopped.status(), Status::Working);
    assert!(!stopped.unread());
    events.extend([at(70, task_notification()), at(80, finished_with(None))]);
    let reported = run(&events);
    assert_eq!(reported.status(), Status::Idle);
    assert!(reported.unread());

    // Mid-turn permission: Needs you, and no message yet.
    let mid_turn = run(&[
        at(10, prompt()),
        at(20, tool_started(Some("a"))),
        at(21, permission(Some("a"))),
    ]);
    assert!(!mid_turn.unread());
}

#[test]
fn an_ended_session_is_not_unread_and_a_resume_clears_it() {
    let mut events = finished_turn();
    events.push(at(50, session_ended()));
    let ended = run(&events);
    assert_eq!(ended.status(), Status::Ended);
    assert!(!ended.unread());

    events.push(at(60, session_started()));
    let resumed = run(&events);
    assert_eq!(resumed.status(), Status::Idle);
    assert!(!resumed.unread(), "resuming the session is looking at it");
}

#[test]
fn a_late_message_from_before_the_prompt_does_not_make_it_unread() {
    // The turn's `Stop` arrives after the next prompt's turn finished without a message.
    let events = [
        at(10, prompt()),
        at(30, prompt()),
        at(40, finished_with(None)),
        at(20, turn_finished()),
    ];
    let state = run(&events);
    assert_eq!(state.status(), Status::Idle);
    assert!(!state.unread());
    assert_eq!(state.last_message_at(), Some(Timestamp::from_micros(20)));
}

#[test]
fn unread_does_not_depend_on_the_arrival_order() {
    let traces = [
        vec![
            at(10, prompt()),
            at(20, turn_finished()),
            at(30, task_notification()),
            at(40, finished_with(None)),
        ],
        vec![
            at(10, prompt()),
            at(20, turn_finished()),
            at(30, prompt()),
            at(40, finished_with(None)),
        ],
        vec![
            at(10, prompt()),
            at(20, finished_with(Some("first"))),
            at(30, prompt()),
            at(40, finished_with(Some("second"))),
        ],
        vec![
            at(10, prompt()),
            at(20, turn_finished()),
            at(30, session_ended()),
            at(40, session_started()),
        ],
    ];
    for events in traces {
        let in_order = run(&events);
        for order in every_order(&events) {
            let state = run(&order);
            for seen_at in [None, Some(15), Some(20), Some(25), Some(45)] {
                let (mut a, mut b) = (in_order.clone(), state.clone());
                if let Some(seen_at) = seen_at {
                    a.mark_seen(Timestamp::from_micros(seen_at));
                    b.mark_seen(Timestamp::from_micros(seen_at));
                }
                assert_eq!(
                    (b.unread(), b.last_message_at()),
                    (a.unread(), a.last_message_at()),
                    "seen {seen_at:?}, {order:#?}"
                );
            }
        }
    }
}

#[test]
fn seen_and_the_message_survive_the_stored_form() {
    let state = seen(run(&finished_turn()), 39);
    let json = serde_json::to_string(&state).expect("serializes");
    let back: SessionState = serde_json::from_str(&json).expect("deserializes");
    assert_eq!(back, state);
    assert!(back.unread());

    // A state stored before either existed reads as never seen, with no message.
    let mut value = serde_json::to_value(&state).expect("serializes");
    value.as_object_mut().expect("object").remove("seen");
    value["marks"]
        .as_object_mut()
        .expect("marks")
        .remove("message");
    let old: SessionState = serde_json::from_value(value).expect("deserializes");
    assert_eq!(old.seen_at(), None);
    assert_eq!(old.last_message_at(), None);
    assert!(!old.unread());
}

#[test]
fn a_session_rebuilt_from_its_facts_gets_its_last_message_back_from_the_store() {
    // The base keeps the preview, not when the message came: none is guessed from it.
    let state = run(&finished_turn());
    let mut rebuilt = SessionState::from_base(&state.base());
    assert_eq!(rebuilt.last_message_at(), None);
    assert!(!rebuilt.unread());

    // The store restores the stored marks; an older one never replaces a newer one.
    let key = |micros, kind| crate::reducer::OrderKey::new(Timestamp::from_micros(micros), kind);
    let finished = nakama_schema::EventKind::TurnFinished;
    rebuilt.restore_unread(Some(key(40, finished)), None);
    rebuilt.restore_unread(Some(key(30, finished)), None);
    assert_eq!(rebuilt.last_message_at(), Some(Timestamp::from_micros(40)));
    assert_eq!(rebuilt.status(), Status::Idle);
    assert!(rebuilt.unread());

    // The user's prompt after it answered it: read, though the prompt itself was trimmed.
    let mut answered = SessionState::from_base(&state.base());
    answered.restore_unread(
        Some(key(40, finished)),
        Some(key(50, nakama_schema::EventKind::TurnStarted)),
    );
    assert_eq!(answered.last_message_at(), Some(Timestamp::from_micros(40)));
    assert!(!answered.unread());
}
