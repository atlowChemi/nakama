//! Running sub-agents (HKH-6, spec question Q48): from `SubagentStart` and `SubagentStop`, and
//! from the background sub-agents a turn end lists, the same in any arrival order.

use nakama_schema::{
    BackgroundSubagent, EventBody, SessionEnded, SessionEvent, SessionUpdated, SubagentActivity,
    SubagentState, TurnFinished,
};

use super::{at, every_order, prompt, run, session_ended, session_started, turn_finished};
use crate::reducer::state::subagents::MAX_SUBAGENTS;
use crate::reducer::{RunningSubagent, STALE_REASON, SessionState, Status};

fn activity(agent: &str, agent_type: Option<&str>, state: SubagentState) -> EventBody {
    EventBody::SessionUpdated(SessionUpdated {
        subagent: Some(SubagentActivity {
            agent_id: agent.to_owned(),
            agent_type: agent_type.map(str::to_owned),
            state,
        }),
        ..SessionUpdated::default()
    })
}

/// `SubagentStart` of a general-purpose sub-agent.
fn start(agent: &str) -> EventBody {
    activity(agent, Some("general-purpose"), SubagentState::Started)
}

/// `SubagentStop`.
fn stop(agent: &str) -> EventBody {
    activity(agent, Some("general-purpose"), SubagentState::Stopped)
}

/// `Stop` listing `agents` as still running in the background.
fn turn_end_listing(agents: &[&str]) -> EventBody {
    EventBody::TurnFinished(TurnFinished {
        background_subagents: Some(
            agents
                .iter()
                .map(|agent| BackgroundSubagent {
                    agent_id: (*agent).to_owned(),
                    agent_type: Some("Explore".to_owned()),
                })
                .collect(),
        ),
        ..TurnFinished::default()
    })
}

fn ids(state: &SessionState) -> Vec<String> {
    state
        .running_subagents()
        .into_iter()
        .map(|agent| agent.agent_id)
        .collect()
}

/// Checks that every order of `events` runs exactly `running`, with `status`.
fn in_every_order(name: &str, events: &[SessionEvent], status: Status, running: &[&str]) {
    for order in every_order(events) {
        let state = run(&order);
        assert_eq!(state.status(), status, "{name}: {order:#?}");
        assert_eq!(ids(&state), running, "{name}: {order:#?}");
    }
}

#[test]
fn a_foreground_subagent_runs_until_it_stops() {
    let started = [at(10, prompt()), at(20, start("a"))];
    in_every_order("started", &started, Status::Working, &["a"]);
    let stopped = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, stop("a")),
        at(40, turn_end_listing(&[])),
    ];
    in_every_order("stopped", &stopped, Status::Idle, &[]);
}

#[test]
fn a_background_subagent_runs_after_the_turn_until_its_stop() {
    // HKH-P1b: `SubagentStart`, then the main `Stop` listing it, then its `SubagentStop`.
    let after_stop = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, turn_end_listing(&["a"])),
    ];
    in_every_order("after the turn", &after_stop, Status::Idle, &["a"]);
    let state = run(&after_stop);
    assert_eq!(
        state.running_subagents(),
        [RunningSubagent {
            agent_id: "a".to_owned(),
            agent_type: Some("general-purpose".to_owned()),
        }],
        "the type from its start wins over the list's"
    );

    let mut stopped = after_stop.to_vec();
    stopped.push(at(50, stop("a")));
    in_every_order("stopped", &stopped, Status::Idle, &[]);
}

#[test]
fn a_lost_stop_ends_at_the_next_turn_end_that_does_not_list_it() {
    let events = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, turn_end_listing(&["a"])),
        at(40, prompt()),
        at(50, turn_end_listing(&[])),
    ];
    in_every_order("unlisted", &events, Status::Idle, &[]);

    // A turn end that does not say which run keeps it.
    let silent = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, turn_end_listing(&["a"])),
        at(40, prompt()),
        at(50, turn_finished()),
    ];
    in_every_order("no list", &silent, Status::Idle, &["a"]);

    // A sub-agent started after the newest list is not judged by it.
    let newer = [
        at(10, prompt()),
        at(20, turn_end_listing(&[])),
        at(30, start("b")),
    ];
    in_every_order("started after the list", &newer, Status::Idle, &["b"]);
}

#[test]
fn a_listed_subagent_runs_without_its_start() {
    // An install with `SubagentStop` but not `SubagentStart`, or a lost start.
    let listed = [at(10, prompt()), at(30, turn_end_listing(&["a"]))];
    in_every_order("listed", &listed, Status::Idle, &["a"]);
    assert_eq!(
        run(&listed).running_subagents()[0].agent_type.as_deref(),
        Some("Explore")
    );
    let stopped = [
        at(10, prompt()),
        at(30, turn_end_listing(&["a"])),
        at(40, stop("a")),
    ];
    in_every_order("stopped", &stopped, Status::Idle, &[]);
    // A stop always ends it, even one stamped before the list.
    let racing = [
        at(10, prompt()),
        at(25, stop("a")),
        at(30, turn_end_listing(&["a"])),
    ];
    in_every_order("stop before the list", &racing, Status::Idle, &[]);
}

#[test]
fn a_session_start_or_end_ends_every_subagent() {
    let restarted = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, turn_end_listing(&["a"])),
        at(40, session_started()),
    ];
    in_every_order("new process", &restarted, Status::Idle, &[]);

    let ended = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, session_ended()),
    ];
    in_every_order("ended", &ended, Status::Ended, &[]);

    // After a stale end, the session revives, but not its sub-agents.
    let state = run(&[
        at(10, prompt()),
        at(20, start("a")),
        at(
            30,
            EventBody::SessionEnded(SessionEnded {
                reason: Some(STALE_REASON.to_owned()),
            }),
        ),
        at(40, start("b")),
    ]);
    assert_eq!(state.status(), Status::Working);
    assert_eq!(ids(&state), ["b"]);
}

#[test]
fn a_session_start_forgets_the_subagents_before_it() {
    // Kept: the stop after the session start. Forgotten: everything older, in any order.
    let events = [
        at(10, prompt()),
        at(20, start("a")),
        at(25, start("b")),
        at(30, turn_end_listing(&["a", "b"])),
        at(40, session_started()),
        at(50, stop("b")),
        at(60, activity("a", None, SubagentState::Stopped)),
    ];
    for order in every_order(&events) {
        let state = run(&order);
        let stored = serde_json::to_value(&state.facts().subagents).unwrap();
        assert_eq!(
            stored,
            serde_json::json!({"agents": {"b": {
                "stopped": {"timestamp": 50, "precedence": 2},
                "agent_type": {"slot": ["general-purpose", {"timestamp": 50, "precedence": 2}]},
            }, "a": {
                "stopped": {"timestamp": 60, "precedence": 2},
                "agent_type": {"slot": null},
            }}}),
            "{order:#?}"
        );
        assert!(state.running_subagents().is_empty());
    }
}

#[test]
fn a_compaction_changes_no_subagent_or_turn() {
    // A compaction reaches the reducer only as `session.updated` facts (HKH-2): no sub-agent,
    // and no turn edge, so the session stays Working mid-turn and Idle between turns.
    let compaction = EventBody::SessionUpdated(SessionUpdated {
        transcript_path: Some("/t.jsonl".to_owned()),
        ..SessionUpdated::default()
    });
    let mid_turn = [
        at(10, prompt()),
        at(20, start("a")),
        at(30, compaction.clone()),
    ];
    in_every_order("auto", &mid_turn, Status::Working, &["a"]);
    let idle = [
        at(10, prompt()),
        at(20, turn_end_listing(&[])),
        at(30, compaction),
    ];
    in_every_order("manual", &idle, Status::Idle, &[]);
}

#[test]
fn many_subagents_stay_bounded_and_keep_the_running_ones() {
    let mut events = vec![at(1, prompt())];
    let total = u64::try_from(MAX_SUBAGENTS).unwrap() + 40;
    for n in 0..total {
        events.push(at(10 + 10 * n, start(&format!("a{n:04}"))));
        if n % 2 == 1 {
            events.push(at(15 + 10 * n, stop(&format!("a{n:04}"))));
        }
    }
    let state = run(&events);
    let running = ids(&state);
    assert_eq!(running.len(), usize::try_from(total / 2).unwrap());
    assert!(running.iter().all(|id| {
        let n: u64 = id[1..].parse().unwrap();
        n.is_multiple_of(2)
    }));
    let stored = serde_json::to_value(state.facts()).unwrap();
    assert_eq!(
        stored["subagents"]["agents"].as_object().unwrap().len(),
        MAX_SUBAGENTS
    );
}

#[test]
fn an_ended_session_shows_no_subagent() {
    let state = run(&[at(10, start("a")), at(20, session_ended())]);
    assert!(state.running_subagents().is_empty());
}
