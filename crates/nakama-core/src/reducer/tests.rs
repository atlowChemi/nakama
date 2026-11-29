//! Reducer tests: every FR-8 transition, FR-9 to FR-13, and replay properties (PRD 03 AC-2).

use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, EventBody, Plan,
    PlanStep, PlanStepStatus, QuestionOrigin, ReportingTool, SCHEMA_VERSION, SessionEnded,
    SessionEvent, SessionKey, SessionStarted, SessionUpdated, Source, SubagentActivity,
    SubagentState, Timestamp, ToolFinished, ToolOutcome, ToolStarted, TurnFailed, TurnFinished,
    TurnStarted,
};

use super::{SessionState, Status, reduce, replay};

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
    })
}

fn tool_finished(id: Option<&str>) -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: id.map(str::to_owned),
        tool_name: "Bash".to_owned(),
        outcome: ToolOutcome::Succeeded,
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
    })
}

fn end_of_turn_question() -> EventBody {
    question(QuestionOrigin::EndOfTurn, Some("wrap"))
}

fn resolved(id: Option<&str>) -> EventBody {
    EventBody::AttentionResolved(AttentionResolved {
        tool_use_id: id.map(str::to_owned),
    })
}

fn turn_finished() -> EventBody {
    EventBody::TurnFinished(TurnFinished {
        last_message_preview: Some("Done.".to_owned()),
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
    for (name, events, expected) in cases {
        assert_eq!(run(&events).status(), expected, "{name}");
    }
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
            "late session ended does not undo a newer prompt",
            vec![
                at(10, session_started()),
                at(30, prompt()),
                at(20, session_ended()),
            ],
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
    assert_eq!(facts.running_subagents().collect::<Vec<_>>(), ["sub-1"]);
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
    assert_eq!(state.facts().running_subagents().count(), 0);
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

/// Random events over few timestamps and tool calls, so ties and reordering are common.
fn random_events(rng: &mut Rng) -> Vec<SessionEvent> {
    const IDS: [Option<&str>; 4] = [None, Some("a"), Some("b"), Some("wrap")];
    let len = 1 + rng.below(30);
    (0..len)
        .map(|_| {
            let id = IDS[rng.below(IDS.len())];
            let body = match rng.below(12) {
                0 => session_started(),
                1 => session_ended(),
                2 => prompt(),
                3 => tool_started(id),
                4 => tool_finished(id),
                5 => permission(id),
                6 => question(QuestionOrigin::AskUserQuestion, id),
                7 => end_of_turn_question(),
                8 => resolved(id),
                9 => turn_finished(),
                10 => turn_failed(),
                _ => EventBody::SessionUpdated(SessionUpdated {
                    title: Some(format!("title {}", rng.below(3))),
                    ..SessionUpdated::default()
                }),
            };
            at(rng.below(20) as u64, body)
        })
        .collect()
}

#[test]
fn replaying_the_same_events_gives_the_same_state() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..500 {
        let events = random_events(&mut rng);
        let applied = run(&events);
        assert_eq!(run(&events), applied, "replay differs for {events:#?}");

        // Applying the rest of the events to a saved state equals replaying all of them.
        for split in 1..events.len() {
            let saved = run(&events[..split]);
            let resumed = events[split..]
                .iter()
                .fold(saved, |state, event| reduce(Some(state), event));
            assert_eq!(resumed, applied, "split at {split} differs for {events:#?}");
        }
    }
}

#[test]
fn an_event_applied_twice_in_a_row_changes_nothing() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for _ in 0..500 {
        let mut state: Option<SessionState> = None;
        for event in &random_events(&mut rng) {
            let once = reduce(state, event);
            let twice = reduce(Some(once.clone()), event);
            assert_eq!(twice, once, "re-applying {event:#?} changed the state");
            state = Some(once);
        }
    }
}
