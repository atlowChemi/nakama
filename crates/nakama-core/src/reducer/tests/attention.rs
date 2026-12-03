//! Attention tests (HKH-3): one wait per call whatever order its hooks arrive in (Q4), the
//! closing rules (Q7, Q48), `AskUserQuestion`, MCP dialogs and the bounds on what is kept.

use nakama_schema::{
    AttentionRequest, AttentionRequested, AttentionResolved, EventBody, QuestionOrigin,
    SessionUpdated, SubagentActivity, SubagentState, ToolFinished, ToolStarted,
};

use super::{
    at, end_of_turn_question, every_order, prompt, question, run, session_started, tool_started,
    turn_finished,
};
use crate::reducer::{ASK_USER_QUESTION, SessionState, Status, replay};

const PROMPT: &str = "prompt-1";
const DIGEST: &str = "0123456789abcdef0123456789abcdef";
const OTHER_DIGEST: &str = "fedcba9876543210fedcba9876543210";
const AGENT: &str = "agent-1";

/// `PreToolUse` of call `id` of `agent` (`None`: the main agent), with the digest of its input.
fn started(id: &str, agent: Option<&str>, digest: &str) -> EventBody {
    EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        summary: Some("touch file".to_owned()),
        prompt_id: Some(PROMPT.to_owned()),
        agent_id: agent.map(str::to_owned),
        input_digest: Some(digest.to_owned()),
        folders: Vec::new(),
    })
}

/// `PostToolUse` of call `id` of `agent`.
fn finished(id: &str, agent: Option<&str>) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: Some(id.to_owned()),
        tool_name: "Bash".to_owned(),
        agent_id: agent.map(str::to_owned),
        ..ToolFinished::default()
    })
}

/// `PermissionRequest`: no call id, the call's prompt, agent and input digest.
fn asks(agent: Option<&str>, digest: &str) -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        agent_id: agent.map(str::to_owned),
        input_digest: Some(digest.to_owned()),
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("touch file".to_owned()),
            message: None,
        })
    })
}

/// `Notification` (`permission_prompt`): the prompt only.
fn reminder() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        reminder: true,
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: None,
            summary: None,
            message: Some("Claude needs your permission".to_owned()),
        })
    })
}

/// `AskUserQuestion`'s question, from `PreToolUse` (with the call id) or `PermissionRequest`
/// (without).
fn ask_user_question(id: Option<&str>) -> EventBody {
    let EventBody::AttentionRequested(mut body) = question(QuestionOrigin::AskUserQuestion, id)
    else {
        unreachable!();
    };
    body.prompt_id = Some(PROMPT.to_owned());
    body.input_digest = Some(DIGEST.to_owned());
    EventBody::AttentionRequested(body)
}

/// An MCP server's form.
fn form(server: &str) -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        mcp_server: Some(server.to_owned()),
        ..AttentionRequested::new(AttentionRequest::Question {
            origin: QuestionOrigin::McpElicitation,
            question: "Pick a color".to_owned(),
            options: Vec::new(),
            multi_select: false,
        })
    })
}

/// An MCP server's form answered (`ElicitationResult`).
fn answered(server: &str) -> EventBody {
    EventBody::AttentionResolved(AttentionResolved {
        prompt_id: Some(PROMPT.to_owned()),
        mcp_server: Some(server.to_owned()),
        ..AttentionResolved::default()
    })
}

fn subagent_stopped(agent: &str) -> EventBody {
    EventBody::SessionUpdated(SessionUpdated {
        subagent: Some(SubagentActivity {
            agent_id: agent.to_owned(),
            agent_type: Some("general-purpose".to_owned()),
            state: SubagentState::Stopped,
        }),
        ..SessionUpdated::default()
    })
}

/// The open waits as (call id, agent, since).
fn waits(state: &SessionState) -> Vec<(Option<String>, Option<String>, u64)> {
    state
        .attentions()
        .into_iter()
        .map(|attention| {
            (
                attention.tool_use_id.clone(),
                attention.agent_id.clone(),
                attention.since().as_micros(),
            )
        })
        .collect()
}

fn wait(
    id: Option<&str>,
    agent: Option<&str>,
    since: u64,
) -> (Option<String>, Option<String>, u64) {
    (id.map(str::to_owned), agent.map(str::to_owned), since)
}

/// Checks that every order of `events` gives `status` and `expected` waits.
fn in_every_order(
    name: &str,
    events: &[nakama_schema::SessionEvent],
    status: Status,
    expected: &[(Option<String>, Option<String>, u64)],
) {
    for order in every_order(events) {
        let state = run(&order);
        assert_eq!(state.status(), status, "{name}: {order:#?}");
        assert_eq!(waits(&state), expected, "{name}: {order:#?}");
    }
}

#[test]
fn a_permission_is_tied_to_its_call_in_every_arrival_order() {
    let events = [
        at(10, session_started()),
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(40, asks(None, DIGEST)),
    ];
    in_every_order(
        "asked",
        &events,
        Status::NeedsYou,
        &[wait(Some("a"), None, 40)],
    );

    // Its own call finishing closes it, however late it arrives.
    let mut done = events.to_vec();
    done.push(at(50, finished("a", None)));
    in_every_order("allowed", &done, Status::Working, &[]);
}

#[test]
fn a_late_tool_started_re_keys_the_attention_to_its_call() {
    // Parallel calls: `b` starts after `a` asked. Tied to `a`, the wait outlives `b`'s events;
    // a wait tied to no call would close on them.
    let events = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(40, asks(None, DIGEST)),
        at(50, started("b", None, OTHER_DIGEST)),
        at(60, finished("b", None)),
    ];
    in_every_order(
        "parallel",
        &events,
        Status::NeedsYou,
        &[wait(Some("a"), None, 40)],
    );

    // Without its `tool.started`, the same request closes on `b`'s events.
    let lost: Vec<_> = events
        .iter()
        .filter(|event| event.timestamp.as_micros() != 30)
        .cloned()
        .collect();
    in_every_order("lost", &lost, Status::Working, &[]);
}

#[test]
fn a_request_whose_call_was_lost_never_ties_to_a_much_later_call() {
    // #208: the request's own `PreToolUse` was lost and its call ended unseen; a later call with
    // the same input is another call. Tied to it, the session would show Needs you for it,
    // dated from the old request.
    const S: u64 = 1_000_000;
    let events = [
        at(10 * S, prompt()),
        at(30 * S, asks(None, DIGEST)),
        at(40 * S, finished("a", None)),
        at(50 * S, started("b", None, DIGEST)),
    ];
    in_every_order("much later", &events, Status::Working, &[]);

    // A `PreToolUse` stamped after its request, within the look-ahead, is still its call.
    let late = [
        at(10 * S, prompt()),
        at(30 * S, asks(None, DIGEST)),
        at(34 * S, started("b", None, DIGEST)),
    ];
    in_every_order(
        "late",
        &late,
        Status::NeedsYou,
        &[wait(Some("b"), None, 30 * S)],
    );

    // Just past the look-ahead, it is not.
    let past = [
        at(10 * S, prompt()),
        at(30 * S, asks(None, DIGEST)),
        at(35 * S + 1, started("b", None, DIGEST)),
    ];
    in_every_order("past", &past, Status::Working, &[]);
    let edge = [
        at(10 * S, prompt()),
        at(30 * S, asks(None, DIGEST)),
        at(35 * S, started("b", None, DIGEST)),
    ];
    in_every_order(
        "edge",
        &edge,
        Status::NeedsYou,
        &[wait(Some("b"), None, 30 * S)],
    );
}

#[test]
fn both_hooks_for_one_prompt_give_one_attention() {
    let events = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(40, asks(None, DIGEST)),
        at(6_040, reminder()),
    ];
    in_every_order(
        "reminded",
        &events,
        Status::NeedsYou,
        &[wait(Some("a"), None, 40)],
    );
}

#[test]
fn a_reminder_opens_a_wait_only_when_its_request_was_lost() {
    let events = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(6_040, reminder()),
    ];
    in_every_order(
        "reminder alone",
        &events,
        Status::NeedsYou,
        &[wait(None, None, 6_040)],
    );
    let state = run(&events);
    assert!(matches!(
        state.attention().map(|attention| attention.request),
        Some(AttentionRequest::Permission {
            tool_name: None,
            message: Some(_),
            ..
        })
    ));

    // The next tool event of the main agent closes it.
    let mut done = events.to_vec();
    done.push(at(7_000, finished("a", None)));
    in_every_order("allowed", &done, Status::Working, &[]);
}

#[test]
fn a_permission_whose_tool_started_was_lost_still_opens_one() {
    let events = [at(20, prompt()), at(40, asks(None, DIGEST))];
    in_every_order("lost", &events, Status::NeedsYou, &[wait(None, None, 40)]);

    // A call that finished before the request is not its call.
    let events = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(35, finished("a", None)),
        at(40, asks(None, DIGEST)),
    ];
    in_every_order(
        "an earlier, finished call",
        &events,
        Status::NeedsYou,
        &[wait(None, None, 40)],
    );
}

#[test]
fn the_newest_open_call_with_the_same_input_is_the_one() {
    // The same command twice in one prompt: the request belongs to the second.
    let events = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(35, finished("a", None)),
        at(40, started("b", None, DIGEST)),
        at(50, asks(None, DIGEST)),
    ];
    in_every_order(
        "repeated",
        &events,
        Status::NeedsYou,
        &[wait(Some("b"), None, 50)],
    );
}

#[test]
fn a_denied_prompt_stays_open_until_the_next_prompt_or_turn_end() {
    // Deny and Esc fire no hook (HKH-P1).
    let asked = [
        at(20, prompt()),
        at(30, started("a", None, DIGEST)),
        at(40, asks(None, DIGEST)),
    ];
    for (name, closing, status) in [
        ("next prompt", prompt(), Status::Working),
        ("turn end", turn_finished(), Status::Idle),
        ("session start", session_started(), Status::Idle),
    ] {
        let mut events = asked.to_vec();
        events.push(at(10_000, closing));
        in_every_order(name, &events, status, &[]);
    }
}

#[test]
fn ask_user_question_is_one_question_and_never_a_permission() {
    let events = [
        at(20, prompt()),
        at(30, ask_user_question(Some("q"))),
        at(33, ask_user_question(None)),
        at(6_033, reminder()),
    ];
    in_every_order(
        "asked",
        &events,
        Status::NeedsYou,
        &[wait(Some("q"), None, 30)],
    );
    let state = run(&events);
    assert!(matches!(
        state.attention().map(|attention| attention.request),
        Some(AttentionRequest::Question {
            origin: QuestionOrigin::AskUserQuestion,
            ..
        })
    ));

    // Answered: its call finishes. Dismissed with Esc: nothing until the next prompt.
    let mut answered = events.to_vec();
    answered.push(at(9_000, finished("q", None)));
    in_every_order("answered", &answered, Status::Working, &[]);
    let mut dismissed = events.to_vec();
    dismissed.push(at(9_000, prompt()));
    in_every_order("dismissed", &dismissed, Status::Working, &[]);

    // The tool name the reducer matches by is the helper's.
    assert_eq!(ASK_USER_QUESTION, "AskUserQuestion");
}

#[test]
fn a_sub_agents_permission_outlives_the_main_turn() {
    // A background sub-agent asks after the main turn's `Stop` (HKH-P1b, Q48).
    let asked = [
        at(10, prompt()),
        at(20, turn_finished()),
        at(30, started("s", Some(AGENT), DIGEST)),
        at(40, asks(Some(AGENT), DIGEST)),
    ];
    in_every_order(
        "after Stop",
        &asked,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 40)],
    );

    // The main agent's next prompt and turn end do not close it.
    let mut main_turn = asked.to_vec();
    main_turn.extend([at(50, prompt()), at(60, turn_finished())]);
    in_every_order(
        "main turn",
        &main_turn,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 40)],
    );

    // Its call finishing, or the sub-agent stopping, does.
    for (name, closing) in [
        ("finished", finished("s", Some(AGENT))),
        ("stopped", subagent_stopped(AGENT)),
    ] {
        let mut events = main_turn.clone();
        events.push(at(70, closing));
        let expected = if name == "finished" {
            Status::Working
        } else {
            Status::Idle
        };
        in_every_order(name, &events, expected, &[]);
    }
}

#[test]
fn a_sub_agents_wait_without_its_call_closes_only_on_its_own_events() {
    let asked = [
        at(10, prompt()),
        at(20, turn_finished()),
        at(40, asks(Some(AGENT), DIGEST)),
    ];
    let mut main = asked.to_vec();
    main.extend([
        at(50, started("m", None, OTHER_DIGEST)),
        at(55, finished("m", None)),
    ]);
    in_every_order(
        "main agent's calls",
        &main,
        Status::NeedsYou,
        &[wait(None, Some(AGENT), 40)],
    );
    let mut own = asked.to_vec();
    own.push(at(50, finished("s", Some(AGENT))));
    in_every_order("its own call", &own, Status::Working, &[]);
}

#[test]
fn the_main_agent_and_a_sub_agent_can_wait_at_once() {
    let events = [
        at(10, prompt()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
        at(40, started("m", None, OTHER_DIGEST)),
        at(50, asks(None, OTHER_DIGEST)),
    ];
    in_every_order(
        "both",
        &events,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 30), wait(Some("m"), None, 50)],
    );
}

#[test]
fn a_newer_wait_of_the_same_agent_replaces_an_older_one() {
    // An agent asks one thing at a time (HKH-P1b): an MCP form proves its call's permission was
    // given, though no hook said so.
    let events = [
        at(10, prompt()),
        at(20, started("mcp", None, DIGEST)),
        at(30, asks(None, DIGEST)),
        at(6_030, reminder()),
        at(9_000, form("server")),
    ];
    in_every_order(
        "form",
        &events,
        Status::NeedsYou,
        &[wait(None, None, 9_000)],
    );
    let state = run(&events);
    let attention = state.attention().unwrap();
    assert_eq!(attention.mcp_server.as_deref(), Some("server"));
    assert!(matches!(
        attention.request,
        AttentionRequest::Question {
            origin: QuestionOrigin::McpElicitation,
            ..
        }
    ));
}

#[test]
fn an_mcp_form_closes_on_its_own_result() {
    let events = [at(10, prompt()), at(20, form("server"))];
    in_every_order("open", &events, Status::NeedsYou, &[wait(None, None, 20)]);

    let mut other = events.to_vec();
    other.push(at(30, answered("other")));
    in_every_order(
        "another server's",
        &other,
        Status::NeedsYou,
        &[wait(None, None, 20)],
    );

    let mut own = events.to_vec();
    own.push(at(30, answered("server")));
    in_every_order("answered", &own, Status::Working, &[]);
}

/// How many requests the stored state keeps.
fn kept(state: &SessionState) -> usize {
    serde_json::to_value(state).unwrap()["marks"]["asked"]
        .as_array()
        .map_or(0, Vec::len)
}

#[test]
fn settled_requests_are_dropped_and_the_rest_bounded() {
    // A new prompt settles every main-agent request for good.
    let state = run(&[
        at(10, prompt()),
        at(20, asks(None, DIGEST)),
        at(30, reminder()),
        at(40, prompt()),
    ]);
    assert_eq!(kept(&state), 0);

    // A sub-agent's are kept across main turns until it stops.
    let state = run(&[
        at(10, asks(Some(AGENT), DIGEST)),
        at(20, prompt()),
        at(30, turn_finished()),
    ]);
    assert_eq!(kept(&state), 1);
    let state = run(&[
        at(10, asks(Some(AGENT), DIGEST)),
        at(20, subagent_stopped(AGENT)),
    ]);
    assert_eq!(kept(&state), 0);

    // A session that never settles anything keeps the newest few.
    let events: Vec<_> = (0..100)
        .map(|n| {
            let mut body = asks(Some(&format!("agent-{n}")), DIGEST);
            if let EventBody::AttentionRequested(request) = &mut body {
                request.prompt_id = Some(format!("prompt-{n}"));
            }
            at(10 + n, body)
        })
        .collect();
    let state = replay(&events).unwrap();
    assert!(kept(&state) <= 32, "{}", kept(&state));

    // Sub-agents that never stop (before `SubagentStop` is installed) are bounded too.
    let events: Vec<_> = (0..400u64)
        .map(|n| {
            at(
                10 + n,
                finished(&format!("s{n}"), Some(&format!("agent-{n}"))),
            )
        })
        .collect();
    let json = serde_json::to_value(replay(&events).unwrap()).unwrap();
    let count = |field: &str| {
        json["marks"][field]
            .as_object()
            .map_or(0, serde_json::Map::len)
    };
    assert!(count("agents") <= 256, "{}", count("agents"));
    assert!(count("calls") <= 256, "{}", count("calls"));
}

#[test]
fn a_request_is_tied_to_a_call_of_its_own_agent_that_started_before_it() {
    // The main agent runs the same command as the sub-agent, started later: the sub-agent's
    // request is still its own call's.
    let events = [
        at(10, prompt()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, started("m", None, DIGEST)),
        at(40, asks(Some(AGENT), DIGEST)),
    ];
    in_every_order(
        "agents",
        &events,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 40)],
    );

    // A call with the same input that starts after the request is not its call when an open
    // one started before it.
    let events = [
        at(10, prompt()),
        at(20, started("a", None, DIGEST)),
        at(30, asks(None, DIGEST)),
        at(40, started("b", None, DIGEST)),
    ];
    in_every_order(
        "later call",
        &events,
        Status::NeedsYou,
        &[wait(Some("a"), None, 30)],
    );
}

/// `PreToolUse` of `id` in another prompt.
fn started_in(prompt_id: &str, id: &str, digest: &str) -> EventBody {
    let EventBody::ToolStarted(mut body) = started(id, None, digest) else {
        unreachable!();
    };
    body.prompt_id = Some(prompt_id.to_owned());
    EventBody::ToolStarted(body)
}

#[test]
fn a_permission_stamped_before_its_own_tool_started_is_still_its_calls() {
    // `PreToolUse` is async and its helper can be stamped after `PermissionRequest`'s: the
    // request then has no call yet, and its own `tool.started` must not close it.
    for agent in [None, Some(AGENT)] {
        let asked = [
            at(10, prompt()),
            at(30, asks(agent, DIGEST)),
            at(32, started("a", agent, DIGEST)),
        ];
        in_every_order(
            "stamped first",
            &asked,
            Status::NeedsYou,
            &[wait(Some("a"), agent, 30)],
        );

        // Its 6 s reminder joins it rather than opening another wait.
        let mut reminded = asked.to_vec();
        reminded.push(at(6_030, reminder()));
        in_every_order(
            "reminded",
            &reminded,
            Status::NeedsYou,
            &[wait(Some("a"), agent, 30)],
        );

        let mut allowed = reminded.clone();
        allowed.push(at(9_000, finished("a", agent)));
        in_every_order("allowed", &allowed, Status::Working, &[]);
    }

    // With an earlier call of the same input finished before it, the later call is its own.
    let events = [
        at(10, prompt()),
        at(20, started("a", None, DIGEST)),
        at(25, finished("a", None)),
        at(30, asks(None, DIGEST)),
        at(32, started("b", None, DIGEST)),
    ];
    in_every_order(
        "after a finished one",
        &events,
        Status::NeedsYou,
        &[wait(Some("b"), None, 30)],
    );
}

#[test]
fn a_request_is_matched_only_within_its_prompt() {
    // Claude Code can run a turn's calls under another prompt id (HKH-P1b, Q48).
    let events = [
        at(10, prompt()),
        at(20, started_in("other-prompt", "a", DIGEST)),
        at(30, asks(None, DIGEST)),
    ];
    in_every_order(
        "other prompt",
        &events,
        Status::NeedsYou,
        &[wait(None, None, 30)],
    );
}

#[test]
fn the_newest_open_call_before_the_request_wins() {
    // Two identical calls running at once: the request belongs to the newer.
    let events = [
        at(10, prompt()),
        at(20, started("a", None, DIGEST)),
        at(25, started("b", None, DIGEST)),
        at(30, asks(None, DIGEST)),
    ];
    in_every_order(
        "two running",
        &events,
        Status::NeedsYou,
        &[wait(Some("b"), None, 30)],
    );
}

#[test]
fn an_end_of_turn_question_closes_when_the_agent_starts_an_unnamed_call() {
    let events = [
        at(10, prompt()),
        at(40, end_of_turn_question()),
        at(42, turn_finished()),
        at(50, tool_started(None)),
    ];
    in_every_order("went on", &events, Status::Working, &[]);
}

#[test]
fn a_foreground_sub_agents_wait_closes_at_the_next_prompt() {
    // Esc at a foreground sub-agent's prompt fires no hook; its turn ends with the next prompt.
    let asked = [
        at(10, prompt()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
    ];
    let mut interrupted = asked.to_vec();
    interrupted.push(at(50, prompt()));
    in_every_order("Esc", &interrupted, Status::Working, &[]);

    // A turn end between the request and the next prompt: a background sub-agent still asking.
    let mut background = asked.to_vec();
    background.extend([at(40, turn_finished()), at(50, prompt())]);
    in_every_order(
        "background",
        &background,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 30)],
    );
}

/// The main agent's `Agent` call `agent` answering `async_launched`: its sub-agent runs in the
/// background.
fn launched_in_background(agent: &str) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: Some("launch".to_owned()),
        tool_name: "Agent".to_owned(),
        background_agent: Some(agent.to_owned()),
        ..ToolFinished::default()
    })
}

#[test]
fn a_prompt_typed_mid_turn_never_closes_a_background_sub_agents_wait() {
    // #208: a background sub-agent asks before the main turn's `Stop`, and the user types a
    // prompt while that turn runs, which fires `UserPromptSubmit` too (HKH-P1b).
    let events = [
        at(10, prompt()),
        at(12, started("launch", None, OTHER_DIGEST)),
        at(13, launched_in_background(AGENT)),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
        at(50, prompt()),
    ];
    in_every_order(
        "launched in the background",
        &events,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 30)],
    );

    // Known only from a later turn end that lists it.
    let listed = [
        at(10, prompt()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
        at(50, prompt()),
        at(
            60,
            EventBody::TurnFinished(nakama_schema::TurnFinished {
                background_subagents: Some(vec![nakama_schema::BackgroundSubagent {
                    agent_id: AGENT.to_owned(),
                    agent_type: None,
                }]),
                ..nakama_schema::TurnFinished::default()
            }),
        ),
    ];
    in_every_order(
        "listed",
        &listed,
        Status::NeedsYou,
        &[wait(Some("s"), Some(AGENT), 30)],
    );

    // Another sub-agent launched in the background does not make this one background.
    let mut other = events.to_vec();
    other[2] = at(13, launched_in_background("agent-2"));
    in_every_order("another one", &other, Status::Working, &[]);

    // Its own events still close it.
    let mut answered = events.to_vec();
    answered.push(at(60, finished("s", Some(AGENT))));
    in_every_order("answered", &answered, Status::Working, &[]);
}

#[test]
fn a_sub_agent_starting_another_call_answered_its_prompt() {
    // Denied, and the sub-agent went on: it asks one call at a time.
    let events = [
        at(10, prompt()),
        at(15, turn_finished()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
        at(40, started("t", Some(AGENT), OTHER_DIGEST)),
    ];
    in_every_order("went on", &events, Status::Working, &[]);
}

#[test]
fn a_reminder_after_its_wait_closed_is_a_wait_of_its_own() {
    // Its request's call had finished: the reminder is for a prompt whose request was lost.
    let events = [
        at(10, prompt()),
        at(20, started("a", None, DIGEST)),
        at(30, asks(None, DIGEST)),
        at(40, finished("a", None)),
        at(6_050, reminder()),
    ];
    in_every_order(
        "after it closed",
        &events,
        Status::NeedsYou,
        &[wait(None, None, 6_050)],
    );
}

#[test]
fn agents_that_still_ask_are_kept_in_any_arrival_order() {
    // More sub-agents than the agent cap, the last ones asking: those are never dropped, and the
    // stored state does not depend on the order the events arrived in.
    let events: Vec<_> = (0..300u64)
        .flat_map(|n| {
            let agent = format!("agent-{n}");
            [
                at(10 + 3 * n, started(&format!("s{n}"), Some(&agent), DIGEST)),
                at(11 + 3 * n, asks(Some(&agent), DIGEST)),
            ]
        })
        .collect();
    let stored = |events: &[nakama_schema::SessionEvent]| {
        let mut value = serde_json::to_value(run(events)).unwrap();
        value["status_since"] = serde_json::Value::Null;
        value
    };
    let in_order = stored(&events);
    assert_eq!(run(&events).attentions().len(), 32, "the newest requests");
    let mut reversed = events.clone();
    reversed.reverse();
    assert_eq!(stored(&reversed), in_order);
    let mut rotated = events.clone();
    rotated.rotate_left(13);
    assert_eq!(stored(&rotated), in_order);
}

#[test]
fn an_interrupted_foreground_wait_stays_closed_however_many_turns_follow() {
    // Esc at a foreground sub-agent's prompt, then many more turns: the main agent keeps only
    // its newest turns, but the closed wait never reopens. No `SubagentStop` settles it.
    let mut events = vec![
        at(10, prompt()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
        at(50, prompt()),
        at(60, turn_finished()),
    ];
    for turn in 1..=40u64 {
        events.push(at(100 * turn, prompt()));
        events.push(at(100 * turn + 50, turn_finished()));
    }
    let in_order = run(&events);
    assert_eq!(in_order.status(), Status::Idle);
    assert!(in_order.attentions().is_empty());

    // The same in other arrival orders, since the request records its own turns: the first few
    // turns shuffled with the request, and the later ones shuffled after them. (A request that
    // arrives after more than `MAX_TURNS` newer turn starts and ends is judged without them.)
    let stored = |state: &SessionState| {
        let mut value = serde_json::to_value(state).unwrap();
        value["status_since"] = serde_json::Value::Null;
        value
    };
    let mut seed = 0x9E37_79B9_u64;
    for _ in 0..50 {
        let mut shuffled = events.clone();
        for range in [0..12, 12..shuffled.len()] {
            let part = &mut shuffled[range];
            for i in (1..part.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                part.swap(i, usize::try_from(seed % (i as u64 + 1)).unwrap());
            }
        }
        let state = run(&shuffled);
        assert_eq!(state.status(), Status::Idle);
        assert_eq!(stored(&state), stored(&in_order));
    }
}

#[test]
fn of_the_calls_after_a_request_the_first_is_its_call() {
    // Stamped before its own `PreToolUse`; an identical call starts later still.
    let events = [
        at(10, prompt()),
        at(30, asks(None, DIGEST)),
        at(40, started("b", None, DIGEST)),
        at(50, started("c", None, DIGEST)),
    ];
    in_every_order(
        "first later",
        &events,
        Status::NeedsYou,
        &[wait(Some("b"), None, 30)],
    );
}

#[test]
fn turns_trimmed_on_arrival_never_close_a_background_wait() {
    // A background sub-agent asks after the main `Stop` (Q48). Seventeen later turns arrive
    // first, so its own turns are older than every kept one and are trimmed on arrival: the
    // request is judged without them, and stays open, as it does in order.
    let later: Vec<_> = (1..=17u64)
        .flat_map(|turn| {
            [
                at(1_000 + 100 * turn, prompt()),
                at(1_050 + 100 * turn, turn_finished()),
            ]
        })
        .collect();
    let own = [
        at(10, prompt()),
        at(15, turn_finished()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
    ];
    let mut in_order = own.to_vec();
    in_order.extend(later.iter().cloned());
    let expected = [wait(Some("s"), Some(AGENT), 30)];
    assert_eq!(waits(&run(&in_order)), expected);

    let mut late = later.clone();
    late.extend([
        own[1].clone(),
        own[2].clone(),
        own[3].clone(),
        own[0].clone(),
    ]);
    assert_eq!(run(&late).status(), Status::NeedsYou);
    assert_eq!(waits(&run(&late)), expected);
}

#[test]
fn a_sub_agents_wait_is_judged_by_its_newest_request() {
    // Two requests of one wait, the newer asked inside a turn that the next prompt interrupted.
    let events = [
        at(10, prompt()),
        at(25, turn_finished()),
        at(30, asks(Some(AGENT), DIGEST)),
        at(35, prompt()),
        at(40, asks(Some(AGENT), DIGEST)),
        at(50, prompt()),
    ];
    in_every_order("newest interrupted", &events, Status::Working, &[]);
}

/// Shuffles `events` in place with a small deterministic generator.
fn shuffle(events: &mut [nakama_schema::SessionEvent], seed: &mut u64) {
    for i in (1..events.len()).rev() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        events.swap(i, usize::try_from(*seed % (i as u64 + 1)).unwrap());
    }
}

/// A background sub-agent that asks after the main `Stop` (Q48), then `later` more main turns.
fn background_wait(later: u64) -> Vec<nakama_schema::SessionEvent> {
    let mut events = vec![
        at(10, prompt()),
        at(15, turn_finished()),
        at(20, started("s", Some(AGENT), DIGEST)),
        at(30, asks(Some(AGENT), DIGEST)),
    ];
    for turn in 1..=later {
        events.push(at(1_000 + 100 * turn, prompt()));
        events.push(at(1_050 + 100 * turn, turn_finished()));
    }
    events
}

#[test]
fn a_turn_end_arriving_after_many_later_turns_still_counts() {
    // R1: the turn end before the request arrives last, after the kept turns filled up. The
    // request is already kept, so it still records it, and its wait stays open.
    let events = background_wait(17);
    let mut late_end: Vec<_> = events
        .iter()
        .filter(|e| e.timestamp.as_micros() != 15)
        .cloned()
        .collect();
    late_end.push(events[1].clone());
    assert_eq!(run(&late_end).status(), Status::NeedsYou);
    assert_eq!(waits(&run(&late_end)), [wait(Some("s"), Some(AGENT), 30)]);
}

#[test]
fn a_background_wait_is_the_same_in_any_arrival_order() {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    for later in [5, 17, 20, 40] {
        let events = background_wait(later);
        let in_order = run(&events);
        assert_eq!(in_order.status(), Status::NeedsYou);
        for _ in 0..300 {
            let mut shuffled = events.clone();
            shuffle(&mut shuffled, &mut seed);
            let state = run(&shuffled);
            assert_eq!(
                (state.status(), waits(&state)),
                (in_order.status(), waits(&in_order)),
                "{later} later turns: {shuffled:#?}"
            );
        }
    }
}
