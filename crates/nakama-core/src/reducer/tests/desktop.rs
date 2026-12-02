//! Claude Desktop's turn tools (HKH-4): the end-of-turn question shows once the turn's `Stop` is
//! in, and the plan's progress follows `update_plan`, in any arrival order.

use nakama_schema::{
    EventBody, Plan, PlanChange, PlanStep, PlanStepStatus, QuestionOrigin, SessionUpdated,
    TurnStarted,
};

use super::{
    at, end_of_turn_question, every_order, prompt, run, tool_finished, tool_started, turn_finished,
};
use crate::reducer::Status;

#[test]
fn a_desktop_question_waits_only_once_its_turn_ended() {
    // `wrap_up` comes about 1.4 s before `Stop` (HKH-P2).
    let asked = [
        at(10, prompt()),
        at(20, tool_started(Some("wrap"))),
        at(21, end_of_turn_question()),
        at(22, tool_finished(Some("wrap"))),
    ];
    for order in every_order(&asked) {
        assert_eq!(run(&order).status(), Status::Working, "{order:#?}");
    }

    let mut stopped = asked.to_vec();
    stopped.push(at(1_420, turn_finished()));
    for order in every_order(&stopped) {
        let state = run(&order);
        assert_eq!(state.status(), Status::NeedsYou, "{order:#?}");
        let attention = state.attention().unwrap();
        assert!(attention.is_end_of_turn());
        assert_eq!(attention.tool_use_id.as_deref(), Some("wrap"));
        assert_eq!(attention.since().as_micros(), 21);
        assert!(state.status_since().as_micros() <= 1_420);
    }

    // The clicked button is the next prompt.
    let mut answered = stopped.clone();
    answered.push(at(5_000, prompt()));
    for order in every_order(&answered) {
        assert_eq!(run(&order).status(), Status::Working, "{order:#?}");
    }

    // Stopped with Desktop's Stop button: no `Stop`, so the question never shows, and the next
    // prompt drops it.
    let mut interrupted = asked.to_vec();
    interrupted.extend([at(9_000, prompt()), at(9_500, turn_finished())]);
    for order in every_order(&interrupted) {
        assert_eq!(run(&order).status(), Status::Idle, "{order:#?}");
    }
}

#[test]
fn a_desktop_question_is_shown_from_the_stop_that_ended_its_turn() {
    let state = run(&[
        at(10, prompt()),
        at(21, end_of_turn_question()),
        at(1_420, turn_finished()),
    ]);
    assert_eq!(state.status(), Status::NeedsYou);
    assert_eq!(state.status_since().as_micros(), 1_420);
    let EventBody::AttentionRequested(asked) = end_of_turn_question() else {
        unreachable!();
    };
    assert!(matches!(
        asked.request,
        nakama_schema::AttentionRequest::Question {
            origin: QuestionOrigin::EndOfTurn,
            ..
        }
    ));
}

fn plan(statuses: &[PlanStepStatus]) -> EventBody {
    EventBody::SessionUpdated(SessionUpdated {
        plan: Some(Plan {
            steps: statuses
                .iter()
                .enumerate()
                .map(|(index, status)| PlanStep {
                    content: format!("step {index}"),
                    status: *status,
                })
                .collect(),
        }),
        ..SessionUpdated::default()
    })
}

fn change(advance: bool, done: &[u32], start: Option<u32>) -> EventBody {
    EventBody::SessionUpdated(SessionUpdated {
        plan_change: Some(PlanChange {
            advance,
            done: done.to_vec(),
            start,
        }),
        ..SessionUpdated::default()
    })
}

#[test]
fn plan_progress_follows_its_changes_in_any_arrival_order() {
    use PlanStepStatus::{Completed as C, InProgress as I, Pending as P};
    let statuses = |events: &[nakama_schema::SessionEvent]| {
        run(events).facts().current_plan().map(|plan| {
            plan.steps
                .iter()
                .map(|step| step.status)
                .collect::<Vec<_>>()
        })
    };
    let events = [
        at(10, plan(&[I, P, P])),
        at(20, change(true, &[], None)),
        at(30, change(true, &[], None)),
    ];
    for order in every_order(&events) {
        assert_eq!(statuses(&order), Some(vec![C, C, I]), "{order:#?}");
        assert_eq!(
            run(&order).facts().current_plan().unwrap().progress(),
            (2, 3)
        );
    }

    // A newer full plan replaces it and every change before it.
    let mut replaced = events.to_vec();
    replaced.extend([
        at(40, plan(&[C, I, P, P])),
        at(50, change(false, &[2], Some(4))),
    ]);
    for order in every_order(&replaced) {
        assert_eq!(statuses(&order), Some(vec![C, C, P, I]), "{order:#?}");
    }

    // A change older than the newest full plan is dropped, and alone it is no plan.
    let early = [at(5, change(true, &[], None)), at(10, plan(&[I, P]))];
    for order in every_order(&early) {
        assert_eq!(statuses(&order), Some(vec![I, P]), "{order:#?}");
    }
    assert_eq!(statuses(&[at(5, change(true, &[], None))]), None);
}

/// Claude Code's own prompt reporting finished background work.
fn task_notification() -> EventBody {
    EventBody::TurnStarted(TurnStarted {
        task_notification: true,
        ..TurnStarted::default()
    })
}

#[test]
fn a_task_notification_turn_answers_no_desktop_question() {
    // A background sub-agent finishes after the turn ended with a question: Claude Code reports
    // it in a turn of its own (Q48), which runs calls of its own and ends with `Stop`.
    let asked = [
        at(10, prompt()),
        at(20, tool_started(Some("wrap"))),
        at(21, end_of_turn_question()),
        at(22, tool_finished(Some("wrap"))),
        at(1_420, turn_finished()),
        at(5_000, task_notification()),
        at(5_100, tool_started(Some("recap"))),
        at(5_101, tool_finished(Some("recap"))),
        at(6_000, turn_finished()),
    ];
    for order in every_order(&asked[4..]).into_iter().take(720) {
        let mut events = asked[..4].to_vec();
        events.extend(order);
        let state = run(&events);
        assert_eq!(state.status(), Status::NeedsYou, "{events:#?}");
        assert_eq!(
            state.attention().unwrap().tool_use_id.as_deref(),
            Some("wrap")
        );
    }

    // The user's next prompt answers it.
    let mut answered = asked.to_vec();
    answered.push(at(9_000, prompt()));
    assert_eq!(run(&answered).status(), Status::Working);
    answered.reverse();
    assert_eq!(run(&answered).status(), Status::Working);
}

/// The plan changes the stored state keeps.
fn kept_changes(events: &[nakama_schema::SessionEvent]) -> serde_json::Value {
    serde_json::to_value(run(events)).unwrap()["facts"]["plan_changes"].clone()
}

#[test]
fn only_changes_since_the_newest_plan_are_stored() {
    use PlanStepStatus::{InProgress as I, Pending as P};
    let events = [
        at(10, plan(&[I, P, P])),
        at(20, change(true, &[], None)),
        at(30, plan(&[I, P, P, P])),
        at(40, change(false, &[1], Some(2))),
    ];
    for order in every_order(&events) {
        let kept = kept_changes(&order);
        let kept = kept.as_array().unwrap();
        assert_eq!(kept.len(), 1, "{order:#?}");
        assert_eq!(kept[0][1], serde_json::json!({"done": [1], "start": 2}));
    }
    // A change with no plan is kept until a plan replaces it.
    assert_eq!(
        kept_changes(&[at(5, change(true, &[], None))])
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        kept_changes(&[at(5, change(true, &[], None)), at(10, plan(&[I]))])
            .as_array()
            .map(Vec::len),
        Some(0)
    );
}

#[test]
fn a_desktop_question_outlasts_many_task_notification_turns() {
    // Each call records whether it ran in a `<task-notification>` turn when it starts, so the
    // main agent trimming its older turns never turns that call into "the agent went on".
    let mut events = vec![
        at(10, prompt()),
        at(20, tool_started(Some("wrap"))),
        at(21, end_of_turn_question()),
        at(22, tool_finished(Some("wrap"))),
        at(1_420, turn_finished()),
        at(5_000, task_notification()),
        at(5_100, tool_started(Some("recap"))),
        at(5_101, tool_finished(Some("recap"))),
        at(6_000, turn_finished()),
    ];
    for turn in 1..=20u64 {
        let base = 10_000 * turn;
        events.extend([
            at(base, task_notification()),
            at(base + 100, tool_started(Some(&format!("recap-{turn}")))),
            at(base + 101, tool_finished(Some(&format!("recap-{turn}")))),
            at(base + 1_000, turn_finished()),
        ]);
    }
    let state = run(&events);
    assert_eq!(state.status(), Status::NeedsYou);
    assert_eq!(
        state.attention().unwrap().tool_use_id.as_deref(),
        Some("wrap")
    );

    // A call of the user's next turn still closes it.
    events.extend([
        at(900_000, prompt()),
        at(900_100, tool_started(Some("next"))),
    ]);
    assert_eq!(run(&events).status(), Status::Working);
}

/// A Desktop question and its `Stop`, then a `<task-notification>` turn with a recap call, then
/// `later` more such turns.
fn question_through_task_notifications(later: u64) -> Vec<nakama_schema::SessionEvent> {
    let mut events = vec![
        at(10, prompt()),
        at(20, tool_started(Some("wrap"))),
        at(21, end_of_turn_question()),
        at(22, tool_finished(Some("wrap"))),
        at(1_420, turn_finished()),
        at(5_000, task_notification()),
        at(5_100, tool_started(Some("recap"))),
        at(5_101, tool_finished(Some("recap"))),
        at(6_000, turn_finished()),
    ];
    for turn in 1..=later {
        let base = 10_000 * turn;
        events.extend([
            at(base, task_notification()),
            at(base + 100, tool_started(Some(&format!("recap-{turn}")))),
            at(base + 101, tool_finished(Some(&format!("recap-{turn}")))),
            at(base + 1_000, turn_finished()),
        ]);
    }
    events
}

#[test]
fn a_late_task_notification_turn_still_leaves_the_question_open() {
    // R2: the recap call is kept before the later turns, and its turn's start and end arrive
    // after them all. The call still records its turn, so it is not the agent going on.
    let events = question_through_task_notifications(17);
    let (first, later) = events.split_at(9);
    let mut arrival: Vec<_> = first[..5].to_vec();
    arrival.extend([first[6].clone(), first[7].clone()]);
    arrival.extend(later.iter().cloned());
    arrival.extend([first[5].clone(), first[8].clone()]);
    assert_eq!(run(&arrival).status(), Status::NeedsYou);

    // The whole recap turn after the later turns, and the later turns newest first.
    let mut whole: Vec<_> = first[..5].to_vec();
    whole.extend(later.iter().rev().cloned());
    whole.extend(first[5..].iter().cloned());
    assert_eq!(run(&whole).status(), Status::NeedsYou);
}

#[test]
fn a_desktop_question_is_the_same_in_any_arrival_order() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    for later in [5, 17, 20, 40] {
        let events = question_through_task_notifications(later);
        let in_order = run(&events);
        assert_eq!(in_order.status(), Status::NeedsYou);
        for _ in 0..300 {
            let mut shuffled = events.clone();
            for i in (1..shuffled.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                shuffled.swap(i, usize::try_from(seed % (i as u64 + 1)).unwrap());
            }
            let state = run(&shuffled);
            assert_eq!(state.status(), Status::NeedsYou, "{later} later turns");
            assert_eq!(
                state.attention(),
                in_order.attention(),
                "{later} later turns"
            );
        }
    }
}

/// [`question_through_task_notifications`], with the first recap call started and finished
/// without a call id: the path that records, for the newest such call, its nearest turn and
/// whether it started after older turns were trimmed.
fn unnamed_recap_through_task_notifications(later: u64) -> Vec<nakama_schema::SessionEvent> {
    let mut events = question_through_task_notifications(later);
    events[6] = at(5_100, tool_started(None));
    events[7] = at(5_101, tool_finished(None));
    events
}

#[test]
fn a_late_task_notification_turn_with_an_unnamed_call_still_leaves_the_question_open() {
    // R2 with a recap call that names no call: kept before the later turns, its turn's start and
    // end arriving after them all.
    for later in [5, 17, 20, 40] {
        let events = unnamed_recap_through_task_notifications(later);
        assert_eq!(run(&events).status(), Status::NeedsYou, "{later} in order");
        let (first, rest) = events.split_at(9);
        let mut arrival: Vec<_> = first[..5].to_vec();
        arrival.extend([first[6].clone(), first[7].clone()]);
        arrival.extend(rest.iter().cloned());
        arrival.extend([first[5].clone(), first[8].clone()]);
        assert_eq!(
            run(&arrival).status(),
            Status::NeedsYou,
            "{later} late turn"
        );

        let mut seed = 0x2545_F491_4F6C_DD1D_u64 ^ later;
        for _ in 0..300 {
            let mut shuffled = events.clone();
            for i in (1..shuffled.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                shuffled.swap(i, usize::try_from(seed % (i as u64 + 1)).unwrap());
            }
            assert_eq!(
                run(&shuffled).status(),
                Status::NeedsYou,
                "{later} shuffled"
            );
        }
    }

    // An unnamed call of the user's next turn still closes it.
    let mut answered = unnamed_recap_through_task_notifications(5);
    answered.extend([at(900_000, prompt()), at(900_100, tool_started(None))]);
    assert_eq!(run(&answered).status(), Status::Working);
}
