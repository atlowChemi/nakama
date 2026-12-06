//! Reducer tests: every FR-8 transition, FR-9 to FR-13, and replay properties (PRD 03 AC-2).

use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, EventBody, EventKind,
    Plan, PlanStep, PlanStepStatus, QuestionOrigin, ReportingTool, SCHEMA_VERSION, SessionEnded,
    SessionEvent, SessionKey, SessionStarted, SessionUpdated, Source, SubagentActivity,
    SubagentState, Timestamp, ToolFinished, ToolOutcome, ToolStarted, TurnFailed, TurnFinished,
    TurnStarted,
};

use super::{RunningSubagent, SessionState, Status, reduce, replay};

mod answered;
mod attention;
mod desktop;
mod subagents;
mod unread;

fn key() -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: "session-1".to_owned(),
    }
}

fn at(micros: u64, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!("{micros}-{}", body.kind()),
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

fn session_started() -> EventBody {
    EventBody::SessionStarted(SessionStarted::default())
}

fn session_ended() -> EventBody {
    EventBody::SessionEnded(SessionEnded {
        reason: Some("logout".to_owned()),
    })
}

fn prompt() -> EventBody {
    EventBody::TurnStarted(TurnStarted::default())
}

fn tool_started(id: Option<&str>) -> EventBody {
    EventBody::ToolStarted(ToolStarted {
        tool_use_id: id.map(str::to_owned),
        tool_name: "Bash".to_owned(),
        summary: Some("cargo test".to_owned()),
        ..Default::default()
    })
}

fn tool_finished(id: Option<&str>) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: id.map(str::to_owned),
        tool_name: "Bash".to_owned(),
        outcome: ToolOutcome::Succeeded,
        child_session: None,
        ..Default::default()
    })
}

fn permission(id: Option<&str>) -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        tool_use_id: id.map(str::to_owned),
        request: AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("rm -rf target".to_owned()),
            message: None,
        },
        prompt_id: None,
        agent_id: None,
        input_digest: None,
        mcp_server: None,
        reminder: false,
    })
}

fn question(origin: QuestionOrigin, id: Option<&str>) -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        tool_use_id: id.map(str::to_owned),
        request: AttentionRequest::Question {
            origin,
            question: "Ship it?".to_owned(),
            options: vec![
                AttentionOption {
                    label: "Yes".to_owned(),
                    description: None,
                },
                AttentionOption {
                    label: "Not yet".to_owned(),
                    description: Some("Keep working".to_owned()),
                },
            ],
            multi_select: false,
        },
        prompt_id: None,
        agent_id: None,
        input_digest: None,
        mcp_server: None,
        reminder: false,
    })
}

fn end_of_turn_question() -> EventBody {
    question(QuestionOrigin::EndOfTurn, Some("wrap"))
}

fn resolved(id: Option<&str>) -> EventBody {
    EventBody::AttentionResolved(AttentionResolved {
        tool_use_id: id.map(str::to_owned),
        ..Default::default()
    })
}

fn turn_finished() -> EventBody {
    EventBody::TurnFinished(TurnFinished {
        last_message_preview: Some("Done.".to_owned()),
        ..TurnFinished::default()
    })
}

fn turn_failed() -> EventBody {
    EventBody::TurnFailed(TurnFailed {
        error: Some("rate limited".to_owned()),
    })
}

fn run(events: &[SessionEvent]) -> SessionState {
    replay(events).expect("at least one event")
}

/// A started session, then a prompt and a tool call on `a`: Working mid-turn, followed by `more`.
fn mid_turn(more: impl IntoIterator<Item = SessionEvent>) -> Vec<SessionEvent> {
    let mut events = vec![
        at(10, session_started()),
        at(20, prompt()),
        at(30, tool_started(Some("a"))),
    ];
    events.extend(more);
    events
}

/// One case: a name, the events in arrival order, and the expected status.
type Case = (&'static str, Vec<SessionEvent>, Status);

fn check(cases: Vec<Case>) {
    let failures: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, events, expected)| {
            let actual = run(&events).status();
            (actual != expected).then(|| format!("{name}: expected {expected:?}, got {actual:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// FR-8: Idle to Working on a prompt or a tool call, and back on turn finished or failed.
#[test]
fn working_and_idle_transitions() {
    let cases: Vec<Case> = vec![
        (
            "session start is Idle",
            vec![at(10, session_started())],
            Status::Idle,
        ),
        (
            "prompt makes Working",
            vec![at(10, session_started()), at(20, prompt())],
            Status::Working,
        ),
        (
            "tool call from Idle makes Working",
            vec![at(10, session_started()), at(20, tool_started(Some("a")))],
            Status::Working,
        ),
        (
            "tool finishing keeps Working",
            mid_turn([at(40, tool_finished(Some("a")))]),
            Status::Working,
        ),
        (
            "turn finished makes Idle",
            mid_turn([at(40, turn_finished())]),
            Status::Idle,
        ),
        (
            "turn failed makes Idle",
            mid_turn([at(40, turn_failed())]),
            Status::Idle,
        ),
    ];
    check(cases);
}

/// FR-8: Working to Needs you on a permission or question, and back when answered or resumed.
#[test]
fn needs_you_transitions() {
    let cases: Vec<Case> = vec![
        (
            "permission makes Needs you",
            mid_turn([at(40, permission(Some("a")))]),
            Status::NeedsYou,
        ),
        (
            "question makes Needs you",
            mid_turn([at(40, question(QuestionOrigin::AskUserQuestion, Some("q")))]),
            Status::NeedsYou,
        ),
        (
            "MCP elicitation makes Needs you",
            mid_turn([at(40, question(QuestionOrigin::McpElicitation, None))]),
            Status::NeedsYou,
        ),
        (
            "tool finishing answers its permission",
            mid_turn([
                at(40, permission(Some("a"))),
                at(50, tool_finished(Some("a"))),
            ]),
            Status::Working,
        ),
        (
            "tool finishing answers its question",
            mid_turn([
                at(40, question(QuestionOrigin::AskUserQuestion, Some("q"))),
                at(50, tool_finished(Some("q"))),
            ]),
            Status::Working,
        ),
        (
            "attention resolved answers it",
            mid_turn([at(40, permission(Some("a"))), at(50, resolved(Some("a")))]),
            Status::Working,
        ),
        (
            "attention resolved without id answers it",
            mid_turn([at(40, permission(Some("a"))), at(50, resolved(None))]),
            Status::Working,
        ),
        (
            "new prompt resumes",
            mid_turn([at(40, permission(Some("a"))), at(50, prompt())]),
            Status::Working,
        ),
        (
            "new tool call resumes an attention without a tool call",
            mid_turn([at(40, permission(None)), at(50, tool_started(Some("b")))]),
            Status::Working,
        ),
        (
            "tool finishing without id resumes",
            mid_turn([at(40, permission(Some("a"))), at(50, tool_finished(None))]),
            Status::Working,
        ),
        (
            "another tool call does not answer a permission",
            mid_turn([
                at(40, permission(Some("a"))),
                at(50, tool_started(Some("b"))),
            ]),
            Status::NeedsYou,
        ),
        (
            "another tool call finishing does not answer a permission",
            mid_turn([
                at(40, permission(Some("a"))),
                at(50, tool_finished(Some("b"))),
            ]),
            Status::NeedsYou,
        ),
        (
            "resolving another tool call does not answer a permission",
            mid_turn([at(40, permission(Some("a"))), at(50, resolved(Some("b")))]),
            Status::NeedsYou,
        ),
        (
            "limit (Q7): one attention at a time, so answering the newer hides the older",
            mid_turn([
                at(35, tool_started(Some("b"))),
                at(40, permission(Some("a"))),
                at(45, permission(Some("b"))),
                at(50, tool_finished(Some("b"))),
            ]),
            Status::Working,
        ),
        (
            "turn finished closes a pending permission",
            mid_turn([at(40, permission(Some("a"))), at(50, turn_finished())]),
            Status::Idle,
        ),
    ];
    check(cases);
}

/// FR-8: any state to Ended on session end, and a resumed session is Idle again.
#[test]
fn ended_transitions() {
    let cases: Vec<Case> = vec![
        (
            "Idle to Ended",
            vec![at(10, session_started()), at(20, session_ended())],
            Status::Ended,
        ),
        (
            "Working to Ended",
            mid_turn([at(40, session_ended())]),
            Status::Ended,
        ),
        (
            "Needs you to Ended",
            mid_turn([at(40, permission(Some("a"))), at(50, session_ended())]),
            Status::Ended,
        ),
        (
            "resumed session after end is Idle",
            vec![
                at(10, session_started()),
                at(20, session_ended()),
                at(30, session_started()),
            ],
            Status::Idle,
        ),
    ];
    check(cases);
}

/// FR-9: a session is created from whatever event arrives first.
#[test]
fn session_is_created_from_any_first_event() {
    let cases: Vec<Case> = vec![
        (
            "first event tool.started is Working",
            vec![at(10, tool_started(Some("a")))],
            Status::Working,
        ),
        (
            "first event prompt is Working",
            vec![at(10, prompt())],
            Status::Working,
        ),
        (
            "first event permission is Needs you",
            vec![at(10, permission(Some("a")))],
            Status::NeedsYou,
        ),
        (
            "first event turn finished is Idle",
            vec![at(10, turn_finished())],
            Status::Idle,
        ),
        (
            "first event session ended is Ended",
            vec![at(10, session_ended())],
            Status::Ended,
        ),
        (
            "first event session updated is Idle",
            vec![at(10, EventBody::SessionUpdated(SessionUpdated::default()))],
            Status::Idle,
        ),
    ];
    check(cases);
}

/// FR-10: an end-of-turn question followed by turn finished is Needs you.
#[test]
fn end_of_turn_question_is_needs_you() {
    let cases: Vec<Case> = vec![
        (
            "end-of-turn question then turn finished is Needs you",
            mid_turn([
                at(40, end_of_turn_question()),
                at(41, tool_finished(Some("wrap"))),
                at(42, turn_finished()),
            ]),
            Status::NeedsYou,
        ),
        (
            "end-of-turn question arriving after turn finished is Needs you",
            mid_turn([
                at(42, turn_finished()),
                at(41, tool_finished(Some("wrap"))),
                at(40, end_of_turn_question()),
            ]),
            Status::NeedsYou,
        ),
        (
            "end-of-turn question answered by a prompt",
            mid_turn([
                at(40, end_of_turn_question()),
                at(42, turn_finished()),
                at(50, prompt()),
            ]),
            Status::Working,
        ),
        (
            "end-of-turn question resolved after the turn is Idle",
            mid_turn([
                at(40, end_of_turn_question()),
                at(42, turn_finished()),
                at(50, resolved(Some("wrap"))),
            ]),
            Status::Idle,
        ),
        (
            "end-of-turn question from an earlier turn is ignored",
            mid_turn([
                at(42, turn_finished()),
                at(50, prompt()),
                at(40, end_of_turn_question()),
            ]),
            Status::Working,
        ),
        (
            "failed turn after end-of-turn question is Idle",
            mid_turn([at(40, end_of_turn_question()), at(42, turn_failed())]),
            Status::Idle,
        ),
    ];
    check(cases);
}

/// FR-12: out-of-order events are ignored per kind of state; ties go by hook precedence.
#[test]
fn older_events_are_ignored_per_kind_of_state() {
    let cases: Vec<Case> = vec![
        (
            "late tool finished does not undo a newer turn finished",
            mid_turn([at(50, turn_finished()), at(40, tool_finished(Some("a")))]),
            Status::Idle,
        ),
        (
            "late tool started does not undo a newer turn finished",
            mid_turn([at(50, turn_finished()), at(40, tool_started(Some("b")))]),
            Status::Idle,
        ),
        (
            "late prompt does not undo a newer turn finished",
            vec![
                at(10, session_started()),
                at(50, turn_finished()),
                at(20, prompt()),
            ],
            Status::Idle,
        ),
        (
            "late turn finished does not undo newer tool activity",
            mid_turn([at(60, tool_started(Some("b"))), at(50, turn_finished())]),
            Status::Working,
        ),
        (
            "late permission for its tool call still applies",
            mid_turn([
                at(50, tool_started(Some("b"))),
                at(40, permission(Some("a"))),
            ]),
            Status::NeedsYou,
        ),
        (
            "late permission older than its own tool finishing is ignored",
            mid_turn([
                at(50, tool_finished(Some("a"))),
                at(40, permission(Some("a"))),
            ]),
            Status::Working,
        ),
        (
            "late permission without a tool call older than newer activity is ignored",
            mid_turn([at(50, tool_finished(Some("b"))), at(40, permission(None))]),
            Status::Working,
        ),
        (
            "late tool finishing older than the attention does not answer it",
            mid_turn([at(50, permission(None)), at(40, tool_finished(Some("a")))]),
            Status::NeedsYou,
        ),
        // FR-12: ties broken by hook precedence.
        (
            "tie: tool finished sorts before turn finished",
            mid_turn([at(50, turn_finished()), at(50, tool_finished(Some("a")))]),
            Status::Idle,
        ),
        (
            "tie: tool started sorts before the permission it raises",
            vec![
                at(10, session_started()),
                at(50, permission(Some("a"))),
                at(50, tool_started(Some("a"))),
            ],
            Status::NeedsYou,
        ),
        (
            "tie: turn finished sorts before session ended",
            mid_turn([at(50, session_ended()), at(50, turn_finished())]),
            Status::Ended,
        ),
    ];
    check(cases);
}

/// The start of a turn that ends with an end-of-turn question on tool call `wrap`.
fn asks_at_end(more: impl IntoIterator<Item = SessionEvent>) -> Vec<SessionEvent> {
    let mut events = vec![
        at(2, prompt()),
        at(3, tool_started(Some("wrap"))),
        at(4, end_of_turn_question()),
        at(5, tool_finished(Some("wrap"))),
    ];
    events.extend(more);
    events
}

/// FR-12: late arrivals around end-of-turn questions and turn boundaries.
#[test]
fn late_arrivals_around_turn_boundaries() {
    let cases: Vec<Case> = vec![
        (
            "late turn finished after a newer resolve of the question is Idle",
            asks_at_end([at(7, resolved(Some("wrap"))), at(6, turn_finished())]),
            Status::Idle,
        ),
        (
            "late question after a late, older turn start is closed by it",
            asks_at_end([
                at(6, turn_finished()),
                at(9, turn_finished()),
                at(7, prompt()),
            ])
            .into_iter()
            .filter(|event| event.timestamp != Timestamp::from_micros(4))
            .chain([at(4, end_of_turn_question())])
            .collect(),
            Status::Idle,
        ),
        (
            "late question older than its own resolve is closed",
            mid_turn([
                at(60, turn_finished()),
                at(70, resolved(Some("wrap"))),
                at(40, end_of_turn_question()),
            ]),
            Status::Idle,
        ),
        (
            "prompt in the same microsecond as the turn finished closes the question",
            asks_at_end([
                at(6, turn_finished()),
                at(6, prompt()),
                at(7, tool_started(Some("b"))),
            ]),
            Status::Working,
        ),
    ];
    check(cases);
}

/// FR-8: Ended has no way out except a newer `session.started`.
#[test]
fn ended_is_terminal_until_a_newer_session_start() {
    let cases: Vec<Case> = vec![
        (
            "prompt after the end does not reopen",
            vec![
                at(10, session_started()),
                at(20, session_ended()),
                at(30, prompt()),
            ],
            Status::Ended,
        ),
        (
            "late session end older than a prompt still ends",
            vec![
                at(10, session_started()),
                at(30, prompt()),
                at(20, session_ended()),
            ],
            Status::Ended,
        ),
        (
            "tool call after the end does not reopen",
            mid_turn([at(40, session_ended()), at(50, tool_started(Some("b")))]),
            Status::Ended,
        ),
        (
            "late session start older than the end does not reopen",
            vec![
                at(20, session_ended()),
                at(30, prompt()),
                at(10, session_started()),
            ],
            Status::Ended,
        ),
        (
            "resumed session then a prompt is Working",
            vec![
                at(10, session_started()),
                at(20, session_ended()),
                at(30, session_started()),
                at(40, prompt()),
            ],
            Status::Working,
        ),
    ];
    check(cases);
}

/// Like [`check`], in every arrival order of each case's events.
fn check_every_order(cases: Vec<Case>) {
    let failures: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, events, expected)| {
            every_order(&events).into_iter().find_map(|order| {
                let actual = run(&order).status();
                (actual != expected).then(|| {
                    let keys: Vec<u64> = order
                        .iter()
                        .map(|event| event.timestamp.as_micros())
                        .collect();
                    format!("{name} in order {keys:?}: expected {expected:?}, got {actual:?}")
                })
            })
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `event` as process `pid` sent it.
fn by(pid: u32, mut event: SessionEvent) -> SessionEvent {
    event.pid = Some(pid);
    event
}

fn ended_because(reason: &str) -> EventBody {
    EventBody::SessionEnded(SessionEnded {
        reason: Some(reason.to_owned()),
    })
}

/// A Claude Desktop session resumed on a new process whose `session.started` never reached
/// Nakama (it was not running, or the hook was lost): the new process's events revive it, in any
/// arrival order. The dead process's own later events do not, nor do events older than the end.
#[test]
fn another_process_revives_an_end_whose_resume_was_missed() {
    let exited = crate::liveness::PROCESS_EXITED_REASON;
    let before = || {
        vec![
            by(100, at(10, session_started())),
            by(100, at(20, prompt())),
        ]
    };
    let exit = |pid| by(pid, at(21, ended_because(exited)));
    let cases: Vec<Case> = vec![
        (
            "liveness ended the old process; the new one prompts",
            [before(), vec![exit(100), by(200, at(30, prompt()))]].concat(),
            Status::Working,
        ),
        (
            "the new process's tool call",
            [
                before(),
                vec![
                    exit(100),
                    by(200, at(30, tool_started(Some("b")))),
                    by(200, at(31, turn_finished())),
                ],
            ]
            .concat(),
            Status::Idle,
        ),
        (
            "a hook's end (Desktop quit), then the relaunched process",
            [
                before(),
                vec![
                    by(100, at(21, ended_because("other"))),
                    by(200, at(30, prompt())),
                ],
            ]
            .concat(),
            Status::Working,
        ),
        (
            "a process exit stored before ends named the process",
            [
                before(),
                vec![at(21, ended_because(exited)), by(200, at(30, prompt()))],
            ]
            .concat(),
            Status::Working,
        ),
        (
            "the dead process's own later event",
            [before(), vec![exit(100), by(100, at(30, prompt()))]].concat(),
            Status::Ended,
        ),
        (
            "another process's event older than the end",
            [before(), vec![by(200, at(15, prompt())), exit(100)]].concat(),
            Status::Ended,
        ),
        (
            "an end that names no process stays hard",
            [
                before(),
                vec![at(21, session_ended()), by(200, at(30, prompt()))],
            ]
            .concat(),
            Status::Ended,
        ),
        (
            "a newer end of the new process ends it again",
            [
                before(),
                vec![
                    exit(100),
                    by(200, at(30, prompt())),
                    by(200, at(40, ended_because(exited))),
                ],
            ]
            .concat(),
            Status::Ended,
        ),
    ];
    check_every_order(cases);
}

/// `event` as another agent's hook reported it: its PID is the hook's shell, new on every hook.
fn from_other_agent(pid: u32, mut event: SessionEvent) -> SessionEvent {
    event.tool = ReportingTool::OtherAgent {
        name: "cursor".to_owned(),
    };
    by(pid, event)
}

/// Only a process liveness could watch, a Claude Code agent with a PID above 1, revives an end:
/// launchd (PID 1, which the helper reports when the agent exited first) and other agents' hook
/// shells (a new PID on every hook) say nothing about the session's process.
#[test]
fn only_a_process_liveness_could_watch_revives_an_end() {
    let before = || {
        vec![
            by(100, at(10, session_started())),
            by(100, at(20, prompt())),
        ]
    };
    let cases: Vec<Case> = vec![
        (
            "launchd after the user's end",
            [
                before(),
                vec![
                    by(100, at(21, ended_because("prompt_input_exit"))),
                    by(1, at(30, turn_finished())),
                ],
            ]
            .concat(),
            Status::Ended,
        ),
        (
            "launchd after an exit end that names no process",
            [
                before(),
                vec![
                    at(21, ended_because(crate::liveness::PROCESS_EXITED_REASON)),
                    by(1, at(30, prompt())),
                ],
            ]
            .concat(),
            Status::Ended,
        ),
        (
            "another agent's next hook after its end",
            vec![
                from_other_agent(501, at(10, prompt())),
                from_other_agent(503, at(20, ended_because("other"))),
                from_other_agent(504, at(30, turn_finished())),
            ],
            Status::Ended,
        ),
    ];
    check_every_order(cases);
}

/// A process that died mid-turn leaves its turn behind: the session revived by another process
/// starts from the end, so a first event that starts no turn (a wait resolved, a call finished)
/// leaves it Idle, with nothing the old process asked still open.
#[test]
fn a_revived_session_leaves_the_dead_processs_turn_behind() {
    let exited = crate::liveness::PROCESS_EXITED_REASON;
    let died = |more: Vec<SessionEvent>| {
        [
            vec![
                by(100, at(10, session_started())),
                by(100, at(20, prompt())),
                by(100, at(21, tool_started(Some("a")))),
                by(100, at(22, permission(Some("a")))),
                by(100, at(23, ended_because(exited))),
            ],
            more,
        ]
        .concat()
    };
    let cases: Vec<Case> = vec![
        (
            "the wait resolved in the new process",
            died(vec![by(200, at(30, resolved(Some("a"))))]),
            Status::Idle,
        ),
        (
            "the old call finished in the new process",
            died(vec![by(200, at(30, tool_finished(Some("a"))))]),
            Status::Idle,
        ),
        (
            "a wait that names no call resolved in the new process",
            died(vec![by(200, at(30, resolved(None)))]),
            Status::Idle,
        ),
        (
            "the new process prompts",
            died(vec![by(200, at(30, prompt()))]),
            Status::Working,
        ),
    ];
    check_every_order(cases);
    let revived = run(&died(vec![by(200, at(30, resolved(Some("a"))))]));
    assert!(revived.attention().is_none(), "{:?}", revived.attention());
    assert!(revived.running_tool().is_none());
}

/// The processes a session keeps are the newest few, so a session resumed many times still
/// revives from its newest process.
#[test]
fn only_the_newest_processes_are_kept() {
    let exited = crate::liveness::PROCESS_EXITED_REASON;
    let mut events = vec![by(1, at(10, session_started()))];
    for pid in 2..40 {
        events.push(by(pid, at(u64::from(pid) * 10, prompt())));
    }
    events.push(by(39, at(1_000, ended_because(exited))));
    events.push(by(40, at(1_010, prompt())));
    assert_eq!(run(&events).status(), Status::Working);
    let stored = serde_json::to_value(run(&events)).expect("serialize");
    let kept = stored["marks"]["processes"].as_array().map_or(0, Vec::len);
    assert!(kept <= 8, "kept {kept} processes");
}

#[test]
fn attention_records_kind_details_and_since() {
    let state = run(&mid_turn([at(40, permission(Some("a")))]));
    let attention = state.attention().expect("attention");
    assert_eq!(attention.since(), Timestamp::from_micros(40));
    assert_eq!(attention.tool_use_id.as_deref(), Some("a"));
    assert!(matches!(
        &attention.request,
        AttentionRequest::Permission { tool_name: Some(tool), summary: Some(summary), .. }
            if tool == "Bash" && summary == "rm -rf target"
    ));
    assert_eq!(state.status_since(), Timestamp::from_micros(40));
}

#[test]
fn end_of_turn_question_keeps_its_options() {
    let state = run(&mid_turn([
        at(40, end_of_turn_question()),
        at(42, turn_finished()),
    ]));
    let attention = state.attention().expect("attention");
    assert!(attention.is_end_of_turn());
    assert_eq!(attention.since(), Timestamp::from_micros(40));
    let AttentionRequest::Question { options, .. } = &attention.request else {
        panic!("expected a question");
    };
    let labels: Vec<_> = options.iter().map(|option| option.label.as_str()).collect();
    assert_eq!(labels, ["Yes", "Not yet"]);
}

#[test]
fn failed_turn_leaves_an_error_marker_until_the_next_prompt() {
    let failed = run(&mid_turn([at(40, turn_failed())]));
    assert_eq!(failed.status(), Status::Idle);
    let error = failed.error().expect("error marker");
    assert_eq!(error.message.as_deref(), Some("rate limited"));
    assert_eq!(error.at, Timestamp::from_micros(40));

    let retried = reduce(Some(failed), &at(50, prompt()));
    assert_eq!(retried.status(), Status::Working);
    assert!(retried.error().is_none());
}

#[test]
fn running_tool_follows_tool_calls() {
    let state = run(&mid_turn([]));
    let tool = state.running_tool().expect("running tool");
    assert_eq!(tool.tool_use_id.as_deref(), Some("a"));
    assert_eq!(tool.summary.as_deref(), Some("cargo test"));
    assert_eq!(tool.since(), Timestamp::from_micros(30));

    let finished = reduce(Some(state), &at(40, tool_finished(Some("a"))));
    assert!(finished.running_tool().is_none());
}

#[test]
fn facts_keep_the_newest_value_even_from_late_events() {
    let mut started = at(
        10,
        EventBody::SessionStarted(SessionStarted {
            title: Some("old title".to_owned()),
            source: None,
            transcript_path: Some("/t.jsonl".to_owned()),
            permission_mode: Some("default".to_owned()),
            effort: Some("high".to_owned()),
        }),
    );
    started.cwd = Some("/work/a".to_owned());
    started.pid = Some(41);
    started.inbox_socket = Some("/tmp/inbox-1".to_owned());
    started.parent_session = Some(SessionKey {
        source: Source::ClaudeCode,
        id: "parent".to_owned(),
    });

    let plan = Plan {
        steps: vec![PlanStep {
            content: "Write tests".to_owned(),
            status: PlanStepStatus::InProgress,
        }],
    };
    let updated = at(
        30,
        EventBody::SessionUpdated(SessionUpdated {
            title: Some("new title".to_owned()),
            permission_mode: Some("plan".to_owned()),
            plan: Some(plan.clone()),
            subagent: Some(SubagentActivity {
                agent_id: "sub-1".to_owned(),
                agent_type: Some("Explore".to_owned()),
                state: SubagentState::Started,
            }),
            ..SessionUpdated::default()
        }),
    );
    let mut finished = at(40, turn_finished());
    finished.cwd = Some("/work/b".to_owned());
    // A prompt from before the turn finished: too old for the status, but its preview is still
    // the newest one, and its title is older than the update's.
    let late_prompt = at(
        20,
        EventBody::TurnStarted(TurnStarted {
            prompt_preview: Some("fix it".to_owned()),
            title: Some("stale title".to_owned()),
            ..TurnStarted::default()
        }),
    );

    let state = run(&[started, updated, finished, late_prompt]);
    let facts = state.facts();
    assert_eq!(state.status(), Status::Idle);
    assert_eq!(facts.title.get().map(String::as_str), Some("new title"));
    assert_eq!(facts.title.updated_at(), Some(Timestamp::from_micros(30)));
    assert_eq!(facts.cwd.get().map(String::as_str), Some("/work/b"));
    assert_eq!(facts.pid.get(), Some(&41));
    assert_eq!(
        facts.inbox_socket.get().map(String::as_str),
        Some("/tmp/inbox-1")
    );
    assert_eq!(
        facts.parent_session.get().map(|parent| parent.id.as_str()),
        Some("parent")
    );
    assert_eq!(facts.tool.get(), Some(&ReportingTool::ClaudeCode));
    assert_eq!(
        facts.transcript_path.get().map(String::as_str),
        Some("/t.jsonl")
    );
    assert_eq!(
        facts.permission_mode.get().map(String::as_str),
        Some("plan")
    );
    assert_eq!(facts.effort.get().map(String::as_str), Some("high"));
    assert_eq!(facts.plan.get(), Some(&plan));
    assert_eq!(
        facts.last_prompt_preview.get().map(String::as_str),
        Some("fix it")
    );
    assert_eq!(
        facts.last_message_preview.get().map(String::as_str),
        Some("Done.")
    );
    assert_eq!(
        state.running_subagents(),
        [RunningSubagent {
            agent_id: "sub-1".to_owned(),
            agent_type: Some("Explore".to_owned()),
        }]
    );
    assert_eq!(state.first_event_at(), Timestamp::from_micros(10));
    assert_eq!(state.last_event_at(), Timestamp::from_micros(40));
}

#[test]
fn late_subagent_start_does_not_undo_its_stop() {
    let activity = |state| {
        EventBody::SessionUpdated(SessionUpdated {
            subagent: Some(SubagentActivity {
                agent_id: "sub-1".to_owned(),
                agent_type: None,
                state,
            }),
            ..SessionUpdated::default()
        })
    };
    let state = run(&[
        at(20, activity(SubagentState::Stopped)),
        at(10, activity(SubagentState::Started)),
    ]);
    assert_eq!(state.running_subagents().len(), 0);
}

#[test]
fn ended_session_records_its_reason() {
    let state = run(&mid_turn([at(40, session_ended())]));
    assert_eq!(state.status(), Status::Ended);
    assert!(state.attention().is_none() && state.running_tool().is_none());
    assert_eq!(
        state.facts().end_reason.get().map(String::as_str),
        Some("logout")
    );
}

/// `body` at `micros`, from a process started in `project` whose shell is now in `cwd`.
fn in_folder(micros: u64, body: EventBody, project: Option<&str>, cwd: &str) -> SessionEvent {
    let mut event = at(micros, body);
    event.project_dir = project.map(str::to_owned);
    event.cwd = Some(cwd.to_owned());
    event
}

fn project_dir(state: &SessionState) -> Option<&str> {
    state.facts().project_dir.get().map(String::as_str)
}

fn start_cwd(state: &SessionState) -> Option<&str> {
    state.facts().start_cwd.get().map(String::as_str)
}

/// Every order of `events`.
fn every_order(events: &[SessionEvent]) -> Vec<Vec<SessionEvent>> {
    if events.len() <= 1 {
        return vec![events.to_vec()];
    }
    let mut orders = Vec::new();
    for (index, first) in events.iter().enumerate() {
        let mut rest = events.to_vec();
        rest.remove(index);
        for mut order in every_order(&rest) {
            order.insert(0, first.clone());
            orders.push(order);
        }
    }
    orders
}

#[test]
fn the_project_folder_does_not_follow_cd() {
    let project = Some("/work/app");
    let events = [
        in_folder(10, session_started(), project, "/work/app"),
        in_folder(20, prompt(), project, "/work/app"),
        // The session ran `cd apps/desktop`: Claude Code's `cwd` follows the shell.
        in_folder(
            30,
            tool_started(Some("a")),
            project,
            "/work/app/apps/desktop",
        ),
        in_folder(
            40,
            tool_finished(Some("a")),
            project,
            "/work/app/apps/desktop",
        ),
        in_folder(50, turn_finished(), project, "/work/app"),
    ];
    for order in every_order(&events[..4]) {
        let mut order = order;
        order.push(events[4].clone());
        let state = run(&order);
        assert_eq!(project_dir(&state), Some("/work/app"));
        assert_eq!(start_cwd(&state), Some("/work/app"));
        assert_eq!(
            state.facts().cwd.get().map(String::as_str),
            Some("/work/app")
        );
    }
    let mid_cd = run(&events[..4]);
    assert_eq!(project_dir(&mid_cd), Some("/work/app"));
    assert_eq!(start_cwd(&mid_cd), Some("/work/app"));
    assert_eq!(
        mid_cd.facts().cwd.get().map(String::as_str),
        Some("/work/app/apps/desktop")
    );
}

#[test]
fn without_a_project_folder_the_first_cwd_stands() {
    // An older helper, or an agent with no project folder: no `project_dir` on any event.
    let events = [
        in_folder(20, prompt(), None, "/work/app"),
        in_folder(30, tool_started(Some("a")), None, "/work/app/src"),
        in_folder(40, tool_finished(Some("a")), None, "/work/app/src/deep"),
    ];
    for order in every_order(&events) {
        let state = run(&order);
        assert_eq!(project_dir(&state), None);
        assert_eq!(start_cwd(&state), Some("/work/app"), "never the latest cwd");
    }
}

#[test]
fn a_session_resumed_in_another_folder_moves_with_its_new_process() {
    // `claude --resume <id>` works from any folder, and the resumed process reports its own
    // project folder. The newest `session.started` decides; the old process's late events do not
    // move it back.
    let events = [
        in_folder(10, session_started(), Some("/work/a"), "/work/a"),
        in_folder(20, prompt(), Some("/work/a"), "/work/a/sub"),
        in_folder(30, session_ended(), Some("/work/a"), "/work/a/sub"),
        in_folder(40, session_started(), Some("/work/b"), "/work/b"),
        in_folder(50, prompt(), Some("/work/b"), "/work/b/sub"),
    ];
    for order in every_order(&events) {
        let state = run(&order);
        assert_eq!(project_dir(&state), Some("/work/b"));
        assert_eq!(start_cwd(&state), Some("/work/b"));
    }

    // A compaction (`session.updated`) or any other event of the same process never moves it.
    let compacted = run(&[
        in_folder(10, session_started(), Some("/work/a"), "/work/a"),
        in_folder(
            20,
            EventBody::SessionUpdated(SessionUpdated::default()),
            Some("/work/elsewhere"),
            "/work/elsewhere",
        ),
    ]);
    assert_eq!(project_dir(&compacted), Some("/work/a"));
    assert_eq!(start_cwd(&compacted), Some("/work/a"));
}

#[test]
fn the_project_folder_from_before_the_first_session_start_is_kept_until_one_carries_it() {
    // Nakama was connected mid-session: no `session.started` yet, so the oldest value stands, and
    // an older helper's `session.started` without a project folder does not clear it.
    let state = run(&[
        in_folder(20, prompt(), Some("/work/a"), "/work/a/sub"),
        in_folder(
            30,
            tool_started(None),
            Some("/work/a"),
            "/work/a/sub/deeper",
        ),
        in_folder(40, session_started(), None, "/work/a/sub/deeper"),
    ]);
    assert_eq!(project_dir(&state), Some("/work/a"));
    assert_eq!(start_cwd(&state), Some("/work/a/sub/deeper"));
}

/// A small deterministic generator, so the property tests need no extra crate.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).expect("below n")
    }
}

/// Builds a well-formed session trace: events in the order the hooks fire, with strictly
/// increasing timestamps.
struct Trace<'r> {
    rng: &'r mut Rng,
    now: u64,
    calls: usize,
    /// Counts the prompts, for their ids.
    prompts: usize,
    /// Counts the sub-agents, for their ids.
    agents: usize,
    /// A sub-agent's permission is still open: it outlives the main agent's turns (Q48).
    open_subagent: bool,
    /// The sub-agents running, as the trace ends in (HKH-6).
    running: std::collections::BTreeSet<String>,
    /// Counts the processes: each `session.started` starts one, possibly in another folder.
    process: usize,
    events: Vec<SessionEvent>,
    /// The status the trace should end in, when it is clear from how it ends.
    expected: Option<Status>,
    /// The tool whose hooks report the current process: a resume can come back under another
    /// (FR-18a).
    tool: ReportingTool,
    /// When the agent last posted a message the user's prompt has not answered since: what
    /// Unread is judged by when the trace ends Idle (FR-18b).
    message: Option<u64>,
}

impl Trace<'_> {
    /// Pushes `body`, from the current process's project folder, with the shell in one of its
    /// subfolders: the project folder changes only with a new process, the `cwd` with any event.
    fn push(&mut self, mut body: EventBody) {
        self.now += 1 + self.rng.below(3) as u64;
        if matches!(body, EventBody::SessionStarted(_)) {
            self.process += 1;
        }
        let project = format!("/work/project-{}", self.process);
        let cwd = match self.rng.below(3) {
            0 => project.clone(),
            n => format!("{project}/sub-{n}"),
        };
        // The folders a call names (spec question Q83): a few shared by several calls, so their
        // order and the cap are exercised too. Each process has its own, like its `cwd`s: a
        // value seen in an earlier run too is ordered by its newest event when its run's start
        // arrives late ([`super::Seen`]).
        if let EventBody::ToolStarted(started) = &mut body {
            started.folders = (0..self.rng.below(3))
                .map(|_| format!("/repos/p{}-r{}", self.process, self.rng.below(12)))
                .collect();
            started.folders.dedup();
        }
        match &body {
            EventBody::SessionStarted(_) => {
                self.tool = match self.rng.below(4) {
                    0 => ReportingTool::ClaudeCodeBackgroundJob,
                    1 => ReportingTool::OtherAgent {
                        name: format!("agent-{}", self.process),
                    },
                    _ => ReportingTool::ClaudeCode,
                };
                self.message = None;
            }
            EventBody::SessionEnded(_) => self.message = None,
            EventBody::TurnStarted(body) if !body.task_notification => self.message = None,
            EventBody::TurnFinished(body) if body.last_message_preview.is_some() => {
                self.message = Some(self.now);
            }
            _ => {}
        }
        let mut event = at(self.now, body);
        event.project_dir = Some(project);
        event.cwd = Some(cwd);
        event.tool = self.tool.clone();
        self.events.push(event);
    }

    fn new_call(&mut self) -> String {
        self.calls += 1;
        format!("call-{}", self.calls)
    }

    fn prompt_id(&self) -> Option<String> {
        (self.prompts > 0).then(|| format!("prompt-{}", self.prompts))
    }

    /// `tool.started` as the helper sends it: with the prompt, the agent and the input digest.
    fn started(&self, id: &str, agent: Option<&str>, digest: &str) -> EventBody {
        EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some(id.to_owned()),
            tool_name: "Bash".to_owned(),
            summary: None,
            prompt_id: self.prompt_id(),
            agent_id: agent.map(str::to_owned),
            input_digest: Some(digest.to_owned()),
            folders: Vec::new(),
        })
    }

    fn finished(id: &str, agent: Option<&str>) -> EventBody {
        EventBody::ToolFinished(ToolFinished {
            tool_use_id: Some(id.to_owned()),
            tool_name: "Bash".to_owned(),
            agent_id: agent.map(str::to_owned),
            ..ToolFinished::default()
        })
    }

    /// `PermissionRequest` as the helper sends it: no call id.
    fn asks(&self, request: AttentionRequest, agent: Option<&str>, digest: &str) -> EventBody {
        EventBody::AttentionRequested(AttentionRequested {
            prompt_id: self.prompt_id(),
            agent_id: agent.map(str::to_owned),
            input_digest: Some(digest.to_owned()),
            ..AttentionRequested::new(request)
        })
    }

    /// `Notification` (`permission_prompt`): the prompt only.
    fn reminder(&self) -> EventBody {
        let mut reminder = AttentionRequested::new(AttentionRequest::Permission {
            tool_name: None,
            summary: None,
            message: Some("Claude needs your permission".to_owned()),
        });
        reminder.prompt_id = self.prompt_id();
        reminder.reminder = true;
        EventBody::AttentionRequested(reminder)
    }

    /// Nakama's own resolution of call `id`'s permission, which got no reminder (HKH-9).
    fn no_reminder(id: &str) -> EventBody {
        EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: Some(id.to_owned()),
            no_reminder: true,
            ..AttentionResolved::default()
        })
    }

    fn bash_permission() -> AttentionRequest {
        AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: None,
            message: None,
        }
    }

    /// `session.updated` for a sub-agent starting or stopping.
    fn subagent_activity(agent_id: &str, state: SubagentState) -> EventBody {
        EventBody::SessionUpdated(SessionUpdated {
            subagent: Some(SubagentActivity {
                agent_id: agent_id.to_owned(),
                agent_type: Some("general-purpose".to_owned()),
                state,
            }),
            ..SessionUpdated::default()
        })
    }

    /// Starts a sub-agent (`SubagentStart`); its id.
    fn start_subagent(&mut self) -> String {
        self.agents += 1;
        let agent_id = format!("agent-{}", self.agents);
        self.push(Self::subagent_activity(&agent_id, SubagentState::Started));
        self.running.insert(agent_id.clone());
        agent_id
    }

    /// `turn.finished`, listing the background sub-agents still running, or sometimes not saying
    /// (an older Claude Code); with the agent's last message, or sometimes without one (an
    /// interrupted turn, or another agent that reports none).
    fn turn_finished(&mut self) {
        let message = (self.rng.below(4) != 0).then(|| "Done.".to_owned());
        let listed = (self.rng.below(4) != 0).then(|| {
            self.running
                .iter()
                .map(|agent_id| nakama_schema::BackgroundSubagent {
                    agent_id: agent_id.clone(),
                    agent_type: Some("general-purpose".to_owned()),
                })
                .collect()
        });
        self.push(EventBody::TurnFinished(TurnFinished {
            last_message_preview: message,
            background_subagents: listed,
        }));
    }

    /// A background sub-agent's call that asks for permission after the main turn ended; left
    /// open sometimes. `agent_id` started before the turn ended.
    fn subagent(&mut self, agent_id: &str) {
        let agent = Some(agent_id);
        let id = self.new_call();
        let digest = format!("digest-{id}");
        if self.rng.below(2) == 0 {
            self.push(self.started(&id, agent, &digest));
            self.push(self.asks(Self::bash_permission(), agent, &digest));
        } else {
            self.push(self.asks(Self::bash_permission(), agent, &digest));
            self.push(self.started(&id, agent, &digest));
        }
        if self.rng.below(3) == 0 {
            self.open_subagent = true;
        } else {
            // Its activity after the main turn ended reads as Working (Q48) until Claude Code's
            // `<task-notification>` turn, or the user's next one.
            self.expected = Some(Status::Working);
            if self.rng.below(2) == 0 {
                self.push(Self::finished(&id, agent));
            }
            self.push(Self::subagent_activity(agent_id, SubagentState::Stopped));
            self.running.remove(agent_id);
        }
    }

    /// A sub-agent in the foreground: it starts, runs a call and stops inside the turn.
    fn foreground_subagent(&mut self) {
        let agent_id = self.start_subagent();
        let id = self.new_call();
        self.push(self.started(&id, Some(&agent_id), &format!("digest-{id}")));
        self.push(Self::finished(&id, Some(&agent_id)));
        self.push(Self::subagent_activity(&agent_id, SubagentState::Stopped));
        self.running.remove(&agent_id);
    }

    /// One tool call, sometimes asking for permission or asking a question.
    fn tool_call(&mut self) {
        let id = self.new_call();
        let digest = format!("digest-{id}");
        let call = id.clone();
        let id = Some(id.as_str());
        match self.rng.below(9) {
            6 => {
                // `PermissionRequest` tied to its call by digest, sometimes with its reminder,
                // and sometimes stamped before its async `PreToolUse`.
                if self.rng.below(2) == 0 {
                    self.push(self.started(&call, None, &digest));
                    self.push(self.asks(Self::bash_permission(), None, &digest));
                } else {
                    self.push(self.asks(Self::bash_permission(), None, &digest));
                    self.push(self.started(&call, None, &digest));
                }
                if self.rng.below(2) == 0 {
                    self.push(self.reminder());
                }
                // Nakama's own answer when no reminder came (HKH-9), or racing a late one.
                if self.rng.below(2) == 0 {
                    self.push(Self::no_reminder(&call));
                }
                self.push(Self::finished(&call, None));
            }
            7 => {
                // `AskUserQuestion`: the question from `PreToolUse` and from `PermissionRequest`.
                let EventBody::AttentionRequested(mut asked) =
                    question(QuestionOrigin::AskUserQuestion, id)
                else {
                    unreachable!();
                };
                asked.prompt_id = self.prompt_id();
                asked.input_digest = Some(digest.clone());
                self.push(EventBody::AttentionRequested(asked.clone()));
                asked.tool_use_id = None;
                self.push(EventBody::AttentionRequested(asked));
                self.push(Self::finished(&call, None));
            }
            8 => {
                // An MCP tool asks for permission, then its server shows a form.
                self.push(self.started(&call, None, &digest));
                self.push(self.asks(Self::bash_permission(), None, &digest));
                let mut form = AttentionRequested::new(AttentionRequest::Question {
                    origin: QuestionOrigin::McpElicitation,
                    question: "Pick one".to_owned(),
                    options: Vec::new(),
                    multi_select: false,
                });
                form.prompt_id = self.prompt_id();
                form.mcp_server = Some("server".to_owned());
                self.push(EventBody::AttentionRequested(form));
                self.push(EventBody::AttentionResolved(AttentionResolved {
                    prompt_id: self.prompt_id(),
                    mcp_server: Some("server".to_owned()),
                    ..AttentionResolved::default()
                }));
                self.push(Self::finished(&call, None));
            }
            0 | 1 => {
                self.push(tool_started(id));
                self.push(tool_finished(id));
            }
            2 => {
                // Allowed after asking.
                self.push(tool_started(id));
                self.push(permission(id));
                self.push(tool_finished(id));
            }
            3 => {
                // Asked through a hook that cannot name the call, then resolved.
                self.push(tool_started(id));
                self.push(permission(None));
                self.push(resolved(None));
                self.push(tool_finished(id));
            }
            4 => {
                // `AskUserQuestion` reports the question instead of `tool.started`.
                self.push(question(QuestionOrigin::AskUserQuestion, id));
                self.push(tool_finished(id));
            }
            _ => {
                // Two calls in parallel; the first asks for permission.
                let other = self.new_call();
                let other = Some(other.as_str());
                self.push(tool_started(id));
                self.push(tool_started(other));
                self.push(permission(id));
                self.push(resolved(id));
                self.push(tool_finished(id));
                self.push(tool_finished(other));
            }
        }
    }

    fn turn(&mut self) {
        self.prompts += 1;
        // Sometimes Claude Code's own turn reporting background work (Q48): it is not the
        // user's prompt, so it leaves an unseen message unread (Q52).
        // Only when no question waits: a question that ended the turn stays open through it.
        let task_notification = self.expected != Some(Status::NeedsYou) && self.rng.below(6) == 0;
        self.push(EventBody::TurnStarted(TurnStarted {
            prompt_id: self.prompt_id(),
            task_notification,
            ..TurnStarted::default()
        }));
        for _ in 0..self.rng.below(4) {
            if self.rng.below(6) == 0 {
                self.foreground_subagent();
            } else {
                self.tool_call();
            }
        }
        if self.rng.below(5) == 0 {
            self.push(EventBody::SessionUpdated(SessionUpdated {
                title: Some(format!("title {}", self.now)),
                ..SessionUpdated::default()
            }));
        }
        // Desktop's plan, then changes to its progress (HKH-4).
        match self.rng.below(4) {
            0 => self.push(EventBody::SessionUpdated(SessionUpdated {
                plan: Some(Plan {
                    steps: (0..3)
                        .map(|n| PlanStep {
                            content: format!("step {n}"),
                            status: PlanStepStatus::Pending,
                        })
                        .collect(),
                }),
                ..SessionUpdated::default()
            })),
            1 => self.push(EventBody::SessionUpdated(SessionUpdated {
                plan_change: Some(nakama_schema::PlanChange {
                    advance: true,
                    ..nakama_schema::PlanChange::default()
                }),
                ..SessionUpdated::default()
            })),
            _ => {}
        }
        match self.rng.below(11) {
            0..=4 => {
                // A sub-agent started in the background outlives the turn (Q48).
                let background = (self.rng.below(3) == 0).then(|| self.start_subagent());
                self.turn_finished();
                self.expected = Some(Status::Idle);
                if let Some(agent_id) = background {
                    self.subagent(&agent_id);
                }
            }
            5 | 6 => {
                self.push(tool_started(Some("wrap")));
                self.push(end_of_turn_question());
                self.push(tool_finished(Some("wrap")));
                self.turn_finished();
                self.expected = Some(Status::NeedsYou);
            }
            7 | 8 => {
                self.push(turn_failed());
                self.expected = Some(Status::Idle);
            }
            9 => {
                // Still mid-turn, waiting on a permission.
                let id = self.new_call();
                self.push(tool_started(Some(&id)));
                self.push(permission(Some(&id)));
                self.expected = Some(Status::NeedsYou);
            }
            _ => {
                // A long command asked for permission through `PermissionRequest`: answered with
                // no reminder, it runs on (Working); reminded, it still waits (HKH-9).
                let id = self.new_call();
                let digest = format!("digest-{id}");
                self.push(self.started(&id, None, &digest));
                self.push(self.asks(Self::bash_permission(), None, &digest));
                let reminded = self.rng.below(2) == 0;
                if reminded {
                    self.push(self.reminder());
                }
                self.push(Self::no_reminder(&id));
                self.expected = Some(if reminded {
                    Status::NeedsYou
                } else {
                    Status::Working
                });
            }
        }
    }

    fn session(rng: &mut Rng) -> Traced {
        let mut trace = Trace {
            rng,
            now: 0,
            calls: 0,
            prompts: 0,
            agents: 0,
            open_subagent: false,
            running: std::collections::BTreeSet::new(),
            process: 0,
            events: Vec::new(),
            expected: None,
            tool: ReportingTool::ClaudeCode,
            message: None,
        };
        if trace.rng.below(5) != 0 {
            trace.push(session_started());
            trace.expected = Some(Status::Idle);
        }
        for _ in 0..=trace.rng.below(3) {
            trace.turn();
        }
        if trace.rng.below(4) == 0 {
            trace.push(session_ended());
            trace.expected = Some(Status::Ended);
            trace.open_subagent = false;
            trace.running.clear();
            if trace.rng.below(2) == 0 {
                trace.push(session_started());
                trace.turn();
            }
        }
        // A sub-agent's open permission outlives every later main-agent turn.
        if trace.open_subagent && trace.expected != Some(Status::Ended) {
            trace.expected = Some(Status::NeedsYou);
        }
        Traced {
            events: trace.events,
            expected: trace.expected,
            tool: trace.tool,
            message: trace.message,
            running: trace.running,
        }
    }
}

/// A trace, with what it should end in.
struct Traced {
    events: Vec<SessionEvent>,
    /// The status, when it is clear from how the trace ends.
    expected: Option<Status>,
    /// The tool whose hooks report the newest process.
    tool: ReportingTool,
    /// When the agent's newest message came, unless the user's prompt (or a session start or
    /// end) came after it.
    message: Option<u64>,
    /// The background sub-agents still running.
    running: std::collections::BTreeSet<String>,
}

/// Everything about a session that must not depend on the order its events arrive in: all of
/// the state except [`SessionState::status_since`].
fn observable(state: &SessionState) -> impl PartialEq + std::fmt::Debug + '_ {
    (
        state.status(),
        state.attentions(),
        state.error(),
        state.running_tool(),
        state.facts(),
        state.facts().current_plan(),
        state.running_subagents(),
        state.first_event_at(),
        state.last_event_at(),
        state.unread(),
        state.last_message_at(),
    )
}

/// Whether the session reads Unread once the user saw it at each of these times, with when its
/// newest message came: what must not depend on the arrival order (FR-18b).
fn unread_timeline(state: &SessionState, seen: &[u64]) -> Vec<(bool, Option<Timestamp>)> {
    seen.iter()
        .map(|&micros| {
            let mut state = state.clone();
            state.mark_seen(Timestamp::from_micros(micros));
            (state.unread(), state.last_message_at())
        })
        .collect()
}

/// The state as the store keeps it, without [`SessionState::status_since`], which depends on the
/// arrival order: a rebuild from the stored events must give the stored state (FR-6, Q32).
fn stored_form(state: &SessionState) -> serde_json::Value {
    let mut value = serde_json::to_value(state).expect("serializes");
    value["status_since"] = serde_json::Value::Null;
    value
}

/// FR-12 and FR-6: delivering a well-formed trace shuffled, with some events delivered twice,
/// gives the same state as delivering it in order, and the in-order state is the one the trace
/// ends in.
///
/// Traces have strictly increasing timestamps. Ties are excluded on purpose: events in the same
/// microsecond are ordered by hook precedence, which is right within a turn but not across turns
/// (a `turn.started` in the same microsecond as the previous `turn.finished` sorts before it, so
/// the session reads Idle until the next tool event). That is an accepted limit of Q3's rule.
#[test]
fn delivery_order_does_not_change_the_state() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut failures = Vec::new();
    let mut first = String::new();
    for case in 0..3_000 {
        let Traced {
            events,
            expected,
            tool,
            message,
            running,
        } = Trace::session(&mut rng);
        let in_order = run(&events);
        if let Some(expected) = expected {
            assert_eq!(in_order.status(), expected, "case {case}: {events:#?}");
        }
        let running_ids: std::collections::BTreeSet<String> = in_order
            .running_subagents()
            .into_iter()
            .map(|agent| agent.agent_id)
            .collect();
        if in_order.status() != Status::Ended {
            assert_eq!(running_ids, running, "case {case}: {events:#?}");
        }
        // FR-18a: the newest process's tool. FR-18b: Unread exactly when Idle with a message
        // since the user's last prompt, until the user sees it.
        assert_eq!(in_order.facts().tool.get(), Some(&tool), "case {case}");
        assert_eq!(
            in_order.unread(),
            in_order.status() == Status::Idle && message.is_some(),
            "case {case}: {events:#?}"
        );
        if let Some(message) = message {
            assert!(
                !unread_timeline(&in_order, &[message])[0].0,
                "case {case}: seen when the message came"
            );
        }
        let last = events.last().map_or(0, |event| {
            usize::try_from(event.timestamp.as_micros()).expect("small")
        });
        let seen: Vec<u64> = (0..4).map(|_| rng.below(last + 2) as u64).collect();

        let mut delivery = events.clone();
        for _ in 0..rng.below(4) {
            let duplicate = delivery[rng.below(delivery.len())].clone();
            delivery.push(duplicate);
        }
        for i in (1..delivery.len()).rev() {
            delivery.swap(i, rng.below(i + 1));
        }
        let shuffled = run(&delivery);
        if observable(&shuffled) != observable(&in_order)
            || stored_form(&shuffled) != stored_form(&in_order)
            || unread_timeline(&shuffled, &seen) != unread_timeline(&in_order, &seen)
        {
            if failures.is_empty() {
                first = format!(
                    "case {case}: in order {:?}, shuffled {:?}\nevents {events:#?}\ndelivered {delivery:#?}",
                    observable(&in_order),
                    observable(&shuffled),
                );
            }
            failures.push(case);
        }
    }
    assert!(
        failures.is_empty(),
        "{} of 3000 cases differ; first: {first}",
        failures.len()
    );
}

/// The last event's kind is the newest event's by order key, whatever order the events arrived in.
#[test]
fn last_event_kind_is_the_newest_events_kind() {
    let first = run(&[at(10, session_started())]);
    assert_eq!(first.last_event_kind(), EventKind::SessionStarted);

    let in_order = run(&mid_turn([
        at(40, tool_finished(Some("a"))),
        at(50, turn_finished()),
    ]));
    assert_eq!(in_order.last_event_kind(), EventKind::TurnFinished);

    // A late tool result does not replace the newer turn end.
    let late = run(&mid_turn([
        at(50, turn_finished()),
        at(40, tool_finished(Some("a"))),
    ]));
    assert_eq!(late.last_event_kind(), EventKind::TurnFinished);

    // On a tie, hook precedence decides: `turn.finished` comes after `tool.finished`.
    let tie = run(&mid_turn([
        at(40, turn_finished()),
        at(40, tool_finished(Some("a"))),
    ]));
    assert_eq!(tie.last_event_kind(), EventKind::TurnFinished);

    let ended = run(&mid_turn([at(40, session_ended())]));
    assert_eq!(ended.last_event_kind(), EventKind::SessionEnded);
}

// --- Host sessions, titles and parents (Claude Desktop) ---

fn hosted(micros: u64, host: &str, host_title: Option<&str>, body: EventBody) -> SessionEvent {
    SessionEvent {
        host_session_id: Some(host.to_owned()),
        host_title: host_title.map(str::to_owned),
        ..at(micros, body)
    }
}

fn titled_prompt(title: &str) -> EventBody {
    EventBody::TurnStarted(TurnStarted {
        title: Some(title.to_owned()),
        ..TurnStarted::default()
    })
}

const HOST: &str = "local_00000000-0000-4000-8000-000000000001";

#[test]
fn the_title_is_the_custom_one_then_the_host_one_then_the_given_one() {
    let other = SessionKey {
        source: Source::ClaudeCode,
        id: "parent".to_owned(),
    };
    let linked = |nested| super::HostLink {
        nested,
        parent: Some(super::ParentLink {
            key: other.clone(),
            title: Some("Given title".to_owned()),
        }),
    };

    // Only the title the starting call gave it.
    let mut state = replay(&[at(10, prompt())]).unwrap();
    assert_eq!(state.title(), None);
    assert!(state.set_host_link(linked(false)));
    assert_eq!(state.title(), Some("Given title"));

    // Desktop's title beats it.
    state.apply(&hosted(20, HOST, Some("Desktop title"), prompt()));
    assert_eq!(state.title(), Some("Desktop title"));

    // A custom title beats both, whenever it arrived.
    state.apply(&at(15, titled_prompt("Custom title")));
    assert_eq!(state.title(), Some("Custom title"));

    // Blank titles are skipped, and a blank host title never hides a real one.
    let state = replay(&[hosted(10, HOST, Some(" "), titled_prompt("  "))]).unwrap();
    assert_eq!(state.title(), None);
    let state = replay(&[
        hosted(10, HOST, Some("Desktop title"), prompt()),
        hosted(20, HOST, Some(" "), prompt()),
    ])
    .unwrap();
    assert_eq!(state.title(), Some("Desktop title"));

    // A nested session's inherited host title is ignored.
    let mut state = replay(&[hosted(10, HOST, Some("Outer title"), prompt())]).unwrap();
    assert!(state.set_host_link(super::HostLink {
        nested: true,
        parent: None
    }));
    assert_eq!(state.title(), None);
}

#[test]
fn the_host_session_stays_where_the_session_started() {
    let state = replay(&[
        hosted(
            20,
            "local_00000000-0000-4000-8000-000000000002",
            None,
            prompt(),
        ),
        hosted(10, HOST, None, prompt()),
        at(30, prompt()),
    ])
    .unwrap();
    assert_eq!(
        state.facts().host_session_id.get().map(String::as_str),
        Some(HOST),
        "the oldest event's, until a session start reports one"
    );
    let resumed = replay(&[
        hosted(10, HOST, None, prompt()),
        hosted(
            40,
            "local_00000000-0000-4000-8000-000000000003",
            None,
            session_started(),
        ),
    ])
    .unwrap();
    assert_eq!(
        resumed.facts().host_session_id.get().map(String::as_str),
        Some("local_00000000-0000-4000-8000-000000000003"),
        "a resumed process moves to its new host session"
    );
    assert_eq!(
        resumed.first_reported("local_00000000-0000-4000-8000-000000000003"),
        Some(super::OrderKey::of(&hosted(
            40,
            "local_00000000-0000-4000-8000-000000000003",
            None,
            session_started()
        )))
    );
    assert_eq!(
        resumed.first_reported(HOST),
        Some(super::OrderKey::of(&hosted(10, HOST, None, prompt()))),
        "a host session it left is still remembered"
    );
    assert_eq!(
        state.first_reported(HOST),
        Some(super::OrderKey::of(&hosted(10, HOST, None, prompt()))),
        "the oldest event that carried it, whatever order they arrived in"
    );
    assert_eq!(
        state.first_reported("local_00000000-0000-4000-8000-00000000000f"),
        None
    );
}

#[test]
fn the_start_source_is_the_newest_session_starts() {
    let started = |micros, source: &str| {
        at(
            micros,
            EventBody::SessionStarted(SessionStarted {
                source: Some(source.to_owned()),
                ..SessionStarted::default()
            }),
        )
    };
    let state = replay(&[
        started(20, "clear"),
        started(10, "startup"),
        at(30, prompt()),
    ])
    .unwrap();
    assert_eq!(state.start_source(), Some("clear"));
    assert_eq!(replay(&[at(10, prompt())]).unwrap().start_source(), None);
}

#[test]
fn a_starting_call_records_the_session_it_started() {
    let call = |micros, title: &str| {
        at(
            micros,
            EventBody::ToolFinished(ToolFinished {
                tool_use_id: Some(format!("call-{micros}")),
                tool_name: "mcp__ccd_session__start_session".to_owned(),
                outcome: ToolOutcome::Succeeded,
                child_session: Some(nakama_schema::ChildSession {
                    host_session_id: HOST.to_owned(),
                    title: Some(title.to_owned()),
                }),
                ..Default::default()
            }),
        )
    };
    for events in [
        [call(10, "Old"), call(20, "New")],
        [call(20, "New"), call(10, "Old")],
    ] {
        let state = replay(&events).unwrap();
        let started = state.facts().child_sessions.get(HOST).unwrap();
        assert_eq!(started.get().unwrap().title.as_deref(), Some("New"));
        assert_eq!(
            state.status(),
            Status::Working,
            "still an ordinary tool call"
        );
    }
}

#[test]
fn the_linked_parent_wins_over_the_reported_one_and_never_the_session_itself() {
    let parent = |id: &str| SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    };
    let link = |key: SessionKey| super::HostLink {
        nested: false,
        parent: Some(super::ParentLink { key, title: None }),
    };
    let mut state = replay(&[SessionEvent {
        parent_session: Some(parent("dispatcher")),
        ..at(10, prompt())
    }])
    .unwrap();
    assert_eq!(state.parent(), Some(&parent("dispatcher")));

    assert!(state.set_host_link(link(parent("starter"))));
    assert!(
        !state.set_host_link(link(parent("starter"))),
        "same link again"
    );
    assert_eq!(state.parent(), Some(&parent("starter")));
    assert!(
        state.set_host_link(link(key())),
        "a link to itself is dropped"
    );
    assert_eq!(state.parent(), Some(&parent("dispatcher")));
    assert!(!state.set_host_link(super::HostLink::default()));
}

/// The folders the current run worked in, in the order it first did.
fn cwds(state: &SessionState) -> Vec<&str> {
    state.facts().cwds.in_run().map(String::as_str).collect()
}

#[test]
fn the_folders_worked_in_are_kept_oldest_first_whatever_the_arrival_order() {
    let project = Some("/scratch/s1");
    let events = [
        in_folder(10, session_started(), project, "/scratch/s1"),
        in_folder(20, tool_started(Some("a")), project, "/repos/app/src"),
        in_folder(30, tool_started(Some("b")), project, "/repos/other"),
        in_folder(40, tool_started(Some("c")), project, "/repos/app/src"),
        in_folder(50, tool_started(Some("d")), project, "/scratch/s1"),
    ];
    for order in every_order(&events) {
        assert_eq!(
            cwds(&run(&order)),
            ["/scratch/s1", "/repos/app/src", "/repos/other"]
        );
    }
}

/// `tool.started` in `cwd` naming `folders` ([`ToolStarted::folders`]).
fn calling(micros: u64, id: &str, cwd: &str, folders: &[&str]) -> SessionEvent {
    in_folder(
        micros,
        EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some(id.to_owned()),
            tool_name: "Read".to_owned(),
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
            ..Default::default()
        }),
        Some("/scratch/s1"),
        cwd,
    )
}

#[test]
fn the_folders_tool_calls_name_join_the_folders_worked_in_whatever_the_arrival_order() {
    // Claude Desktop keeps the shell in the session's own folder: the calls reach the
    // repositories through absolute paths only (spec question Q83).
    let events = [
        in_folder(10, session_started(), Some("/scratch/s1"), "/scratch/s1"),
        calling(20, "a", "/scratch/s1", &["/repos/app/src"]),
        // One call naming two folders: those first seen in the same event are ordered by name.
        calling(30, "b", "/scratch/s1", &["/repos/other", "/repos/app"]),
        calling(40, "c", "/scratch/s1", &["/repos/app/src"]),
    ];
    for order in every_order(&events) {
        assert_eq!(
            cwds(&run(&order)),
            [
                "/scratch/s1",
                "/repos/app/src",
                "/repos/app",
                "/repos/other"
            ]
        );
    }
}

#[test]
fn a_call_names_at_most_the_schemas_cap_of_folders() {
    let folders: Vec<String> = (0..nakama_schema::limits::TOOL_FOLDERS + 2)
        .map(|index| format!("/repos/r{index:02}"))
        .collect();
    let named: Vec<&str> = folders.iter().map(String::as_str).collect();
    let state = run(&[
        in_folder(10, session_started(), Some("/scratch/s1"), "/scratch/s1"),
        calling(20, "a", "/scratch/s1", &named),
    ]);
    let mut kept = cwds(&state);
    kept.retain(|folder| folder.starts_with("/repos/"));
    assert_eq!(kept, named[..nakama_schema::limits::TOOL_FOLDERS]);
}

#[test]
fn only_the_folders_worked_in_most_recently_are_kept() {
    use super::Seen;
    let cap = Seen::<String>::CAP;
    let events: Vec<_> = (0..cap + 4)
        .map(|index| {
            in_folder(
                10 * (index as u64 + 1),
                tool_started(None),
                None,
                &format!("/repos/r{index:02}"),
            )
        })
        .collect();
    let newest: Vec<_> = (4..cap + 4)
        .map(|index| format!("/repos/r{index:02}"))
        .collect();
    let forward = run(&events);
    let mut backward_events = events.clone();
    backward_events.reverse();
    let backward = run(&backward_events);
    assert_eq!(cwds(&forward), newest);
    assert_eq!(cwds(&backward), newest);
}

#[test]
fn the_folders_of_the_current_run_are_those_seen_since_its_start() {
    // Run 1 works in `app` and `old`; a resume (run 2) works in `app` again and in `new`.
    let project = Some("/scratch/s1");
    let events = [
        in_folder(10, session_started(), project, "/scratch/s1"),
        in_folder(20, tool_started(Some("a")), project, "/repos/old"),
        in_folder(30, tool_started(Some("b")), project, "/repos/app"),
        in_folder(100, session_started(), project, "/scratch/s1"),
        in_folder(110, tool_started(Some("c")), project, "/repos/new"),
        in_folder(120, tool_started(Some("d")), project, "/repos/app"),
    ];
    for order in every_order(&events) {
        let state = run(&order);
        // Run 2 first worked in `new`, then `app` (seen in run 1 too); `old` is not in run 2.
        assert_eq!(cwds(&state), ["/scratch/s1", "/repos/new", "/repos/app"]);
        assert_eq!(
            state.run_started().map(|key| key.timestamp().as_micros()),
            Some(100)
        );
    }
}
