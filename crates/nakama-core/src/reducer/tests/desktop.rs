//! Claude Desktop's turn tools (HKH-4): the end-of-turn question shows once the turn's `Stop` is
//! in, and the plan's progress follows `update_plan`, in any arrival order.

use nakama_schema::{
    EventBody, Plan, PlanChange, PlanStep, PlanStepStatus, QuestionOrigin, SessionUpdated,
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
