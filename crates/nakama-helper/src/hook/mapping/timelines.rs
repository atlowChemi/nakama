//! Golden tests from the probes' sanitized timelines (HKH-P1, HKH-P1b, HKH-P2, RPL-P2): every hook run of
//! a scenario goes through the mapping, and the events through the backend's reducer
//! (`nakama_core::reducer`), as Nakama would see them. At chosen moments the session must have
//! the status and attention the scenario shows, and must have the same state whatever order the
//! events up to then arrived in.
//!
//! The timelines are `docs/probes/fixtures/<probe>/<scenario>.jsonl`; their format is in
//! `docs/probes/fixtures/README.md`. A hook run's time (`t_ms`) becomes its event's timestamp.

use std::fs;
use std::path::{Path, PathBuf};

use nakama_core::reducer::{SessionState, Status, replay};
use nakama_schema::{
    AttentionRequest, HELD_MESSAGE, QuestionOrigin, ReportingTool, SessionEvent, Timestamp,
};
use serde_json::Value;

use super::{Envelope, to_event};
use crate::hook::guards::Origin;
use crate::hook::parse_payload;

/// What a session shows at one moment of a scenario.
#[derive(Debug, Clone, Copy)]
enum Want {
    Idle,
    /// Idle, with the failed turn's error.
    Failed,
    Working,
    /// Needs you for a permission, asked at `since` (ms), tied to its call; `agent` when a
    /// sub-agent asked.
    Permission {
        since: u64,
        agent: bool,
    },
    /// Needs you for a question from `origin`, asked at `since` (ms).
    Question {
        origin: QuestionOrigin,
        since: u64,
    },
    /// Needs you for a peer message held for approval in the session (Q86), since `since` (ms).
    Held {
        since: u64,
    },
}

use Want::{Failed, Held, Idle, Permission, Question, Working};

const fn held(since: u64) -> Want {
    Held { since }
}

const fn main(since: u64) -> Want {
    Permission {
        since,
        agent: false,
    }
}

const fn sub(since: u64) -> Want {
    Permission { since, agent: true }
}

const fn asks(since: u64) -> Want {
    Question {
        origin: QuestionOrigin::AskUserQuestion,
        since,
    }
}

const fn ends_with_question(since: u64) -> Want {
    Question {
        origin: QuestionOrigin::EndOfTurn,
        since,
    }
}

const fn form(since: u64) -> Want {
    Question {
        origin: QuestionOrigin::McpElicitation,
        since,
    }
}

/// Each scenario, with what its session shows after the hook run at each time (ms).
const SCENARIOS: &[(&str, &[(u64, Want)])] = &[
    // HKH-P1: permission prompts in a terminal and in Claude Desktop.
    (
        "hkh-p1/cli-allow",
        &[(1155, main(1155)), (4117, Working), (5883, Idle)],
    ),
    (
        "hkh-p1/cli-allow-after-wait",
        &[
            (1279, main(1279)),
            (7306, main(1279)),
            (21925, Working),
            (23489, Idle),
        ],
    ),
    (
        "hkh-p1/cli-background-esc",
        &[(4019, main(4019)), (5643, Working), (7101, Idle)],
    ),
    // Deny and Esc fire nothing: the wait stays open until the next prompt.
    ("hkh-p1/cli-deny", &[(1229, main(1229)), (6505, Working)]),
    ("hkh-p1/cli-esc", &[(11837, main(11837)), (86552, Working)]),
    (
        "hkh-p1/cli-login-failure",
        &[(12841, Failed), (48989, Failed), (63562, Idle)],
    ),
    (
        "hkh-p1/desktop-allow",
        &[(2041, main(2041)), (3751, Working), (8395, Idle)],
    ),
    (
        "hkh-p1/desktop-allow-after-wait",
        &[
            (1840, main(1840)),
            (7846, main(1840)),
            (33344, Working),
            (36925, Idle),
        ],
    ),
    (
        "hkh-p1/desktop-background-stop",
        &[
            (4868, main(4868)),
            (10873, main(4868)),
            (14497, Working),
            (223_804, Working),
        ],
    ),
    (
        "hkh-p1/desktop-deny",
        &[(2213, main(2213)), (15273, Working)],
    ),
    (
        "hkh-p1/desktop-esc",
        &[(4349, main(4349)), (24393, Working)],
    ),
    // HKH-P1b: `AskUserQuestion` is one question, never a permission too.
    (
        "hkh-p1b/cli-ask-user-question",
        &[
            (3632, asks(3632)),
            (3634, asks(3632)),
            (7675, Working),
            (9053, Idle),
            (15376, asks(15371)),
            (21214, Working),
        ],
    ),
    (
        "hkh-p1b/desktop-ask-user-question",
        &[
            (1826, asks(1821)),
            (7832, asks(1821)),
            (11197, Working),
            (12339, Idle),
            (21414, asks(21412)),
            (38918, Working),
        ],
    ),
    // A background sub-agent asks after the main turn's `Stop`.
    (
        "hkh-p1b/cli-subagent",
        &[
            (5799, Idle),
            (6743, sub(6743)),
            (12385, Working),
            (17330, Idle),
            (19540, main(19540)),
        ],
    ),
    (
        "hkh-p1b/desktop-subagent",
        &[
            (3252, Idle),
            (3519, sub(3519)),
            (9536, sub(3519)),
            (10339, Working),
            (13124, Idle),
        ],
    ),
    // Calls in one message ask one at a time; a denial ends the batch with no hook.
    (
        "hkh-p1b/cli-batch",
        &[
            (2676, main(2676)),
            (4161, Working),
            (4485, main(4485)),
            (9414, Working),
            (9734, main(9734)),
            (16049, Idle),
            (21410, main(21410)),
            (22636, main(22636)),
            (27882, Working),
        ],
    ),
    (
        "hkh-p1b/desktop-batch",
        &[
            (1703, main(1703)),
            (7709, main(1703)),
            (12384, Working),
            (18772, main(12765)),
            (25467, main(19459)),
            (33446, Idle),
            (44558, main(44558)),
            (62171, Working),
        ],
    ),
    // The terminal shows MCP forms; Claude Desktop declines them itself, so they never wait.
    (
        "hkh-p1b/cli-elicitation",
        &[
            (3542, main(3542)),
            (9558, main(3542)),
            (10017, form(10017)),
            (16927, Working),
            (18360, Idle),
            (29695, main(29695)),
            (34307, form(34307)),
            (37917, Working),
            (39208, Idle),
        ],
    ),
    (
        "hkh-p1b/desktop-elicitation",
        &[
            (2483, main(2483)),
            (12307, main(2483)),
            (12330, main(2483)),
            (12350, Working),
            (13518, Idle),
            (26175, main(24525)),
            (28256, Idle),
            (96644, main(96644)),
        ],
    ),
    // A call a rule refuses never asks.
    ("hkh-p1b/cli-deny-rule", &[(4827, Working), (10520, Idle)]),
    (
        "hkh-p1b/desktop-deny-rule",
        &[(1584, Working), (5312, Idle)],
    ),
    // HKH-6: a compaction never changes turn state. A manual `/compact` opens no turn, and an
    // automatic one runs inside a turn that goes on, until thrashing ends it with `StopFailure`.
    (
        "hkh-p1b/cli-compact-manual",
        &[(11629, Idle), (11787, Idle)],
    ),
    (
        "hkh-p1b/desktop-compact-manual",
        &[(4828, Idle), (4988, Idle)],
    ),
    (
        "hkh-p1b/cli-auto-compact",
        &[
            (12977, Working),
            (15052, Working),
            (31974, Working),
            (32136, Working),
            (50191, Working),
            (65765, Working),
            (67162, Failed),
            (127_222, Failed),
        ],
    ),
    // HKH-P2: Claude Desktop's `wrap_up` question shows once the turn's `Stop` is in; the
    // clicked button is the next prompt.
    (
        "hkh-p2/desktop-wrap-up-question",
        &[
            (3347, main(3347)),
            (6987, Working),
            (9638, Working),
            (11029, ends_with_question(9631)),
            (14480, Working),
            (16600, Idle),
        ],
    ),
    ("hkh-p2/cli-idle-prompt", &[(1641, Idle), (61825, Idle)]),
    (
        "hkh-p2/desktop-plain-question",
        &[(1662, Idle), (77400, Idle)],
    ),
    // RPL-P2 (Q86, PRD 09 AC-8): a terminal holding a peer message for approval reminds with
    // its own message and no `PermissionRequest`: a held message, never a permission. The
    // session's next event closes it; one still held keeps its wait.
    (
        "rpl-p2/cli-bypass-busy",
        &[
            (1494, Working),
            (9374, held(9374)),
            (31361, Working),
            (31509, Working),
            (33852, Idle),
        ],
    ),
    (
        "rpl-p2/cli-bypass-held",
        &[
            (10747, Idle),
            (111_234, held(111_234)),
            (122_377, Working),
            (126_096, Idle),
            (142_166, held(142_166)),
            (356_083, held(142_166)),
        ],
    ),
    (
        "rpl-p2/cli-bypass-no-permission-request",
        &[
            (4885, Working),
            (5110, Working),
            (6694, Idle),
            (66879, Idle),
        ],
    ),
    // Desktop fires nothing for a held message.
    (
        "rpl-p2/desktop-bypass-held",
        &[(2676, Idle), (1_000_000, Idle)],
    ),
];

/// When the scenarios start, in microseconds since the epoch.
const START_US: u64 = 1_764_400_000_000_000;

fn timelines_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/probes/fixtures")
}

/// The scenario's hook runs mapped to events, each with its time in ms, in the order they ran.
fn events(scenario: &str) -> Vec<(u64, SessionEvent)> {
    events_stamped(scenario, false)
}

/// [`events`], with each `PermissionRequest` stamped 1 ms before the `PreToolUse` of its call
/// when `early`: `PreToolUse` runs async, so its helper can be stamped later.
fn events_stamped(scenario: &str, early: bool) -> Vec<(u64, SessionEvent)> {
    events_with(scenario, early, &[])
}

/// [`events_stamped`], with `extra` hook runs added after the scenario's own.
fn events_with(scenario: &str, early: bool, extra: &[Value]) -> Vec<(u64, SessionEvent)> {
    let path = timelines_dir().join(format!("{scenario}.jsonl"));
    let mut text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{scenario}: {error}"));
    for record in extra {
        text.push_str(&record.to_string());
        text.push('\n');
    }
    let mut events = Vec::new();
    for (line, record) in text.lines().enumerate() {
        let record: Value = serde_json::from_str(record).unwrap();
        let Some(hook) = record["hook"].as_str() else {
            continue;
        };
        let mut t_ms = record["t_ms"].as_u64().unwrap();
        if early && hook == "PermissionRequest" {
            let input = &record["payload"]["tool_input"];
            let agent = &record["payload"]["agent_id"];
            if let Some(pre) = text
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter(|other| {
                    other["hook"] == "PreToolUse"
                        && other["payload"]["tool_input"] == *input
                        && other["payload"]["agent_id"] == *agent
                        && other["t_ms"].as_u64().is_some_and(|at| at <= t_ms)
                })
                .filter_map(|other| other["t_ms"].as_u64())
                .max()
            {
                t_ms = pre.saturating_sub(1);
            }
        }
        let mut payload = serde_json::to_vec(&record["payload"]).unwrap();
        let envelope = Envelope {
            id: format!("{scenario}-{line}"),
            timestamp: Timestamp::from_micros(START_US + t_ms * 1000),
            origin: Origin {
                tool: ReportingTool::ClaudeCode,
                pid: 4242,
                project_dir: None,
                host_session_id: record["host_session_id"].as_str().map(str::to_owned),
                host_title: None,
                parent_session: None,
                inbox_socket: None,
            },
            entrypoint: record["entrypoint"].as_str().map(str::to_owned),
        };
        if let Some(event) = to_event(hook, parse_payload(&mut payload).unwrap(), envelope) {
            events.push((t_ms, event));
        }
    }
    events.sort_by_key(|(t_ms, _)| *t_ms);
    events
}

/// Everything about a session that must not depend on the order its events arrive in.
fn observable(state: &SessionState) -> impl PartialEq + std::fmt::Debug + '_ {
    (
        state.status(),
        state.attentions(),
        state.error().cloned(),
        state.running_tool().cloned(),
        state.running_subagents(),
        state.facts(),
        state.last_event_key(),
    )
}

/// What is wrong with `state` for `want`, if anything.
fn mismatch(state: &SessionState, want: Want) -> Option<String> {
    let since = |ms: u64| Timestamp::from_micros(START_US + ms * 1000);
    let attentions = state.attentions();
    let ok = match want {
        Idle => state.status() == Status::Idle && state.error().is_none(),
        Failed => state.status() == Status::Idle && state.error().is_some(),
        Working => state.status() == Status::Working,
        Permission { since: ms, agent } => {
            state.status() == Status::NeedsYou
                && attentions.len() == 1
                && attentions[0].since() == since(ms)
                && attentions[0].tool_use_id.is_some()
                && attentions[0].agent_id.is_some() == agent
                && matches!(
                    &attentions[0].request,
                    AttentionRequest::Permission {
                        tool_name: Some(_),
                        ..
                    }
                )
        }
        Question { origin, since: ms } => {
            state.status() == Status::NeedsYou
                && attentions.len() == 1
                && attentions[0].since() == since(ms)
                && matches!(
                    &attentions[0].request,
                    AttentionRequest::Question { origin: asked, options, .. }
                        if *asked == origin && !options.is_empty()
                )
        }
        Held { since: ms } => {
            state.status() == Status::NeedsYou
                && attentions.len() == 1
                && attentions[0].since() == since(ms)
                && is_held(&attentions[0])
        }
    };
    (!ok).then(|| format!("want {want:?}, got {:?} {attentions:#?}", state.status()))
}

/// Whether `attention` is a held peer message (Q86), with Claude Code's message, on no call.
fn is_held(attention: &nakama_core::reducer::Attention) -> bool {
    attention.tool_use_id.is_none()
        && attention.agent_id.is_none()
        && matches!(
            &attention.request,
            AttentionRequest::HeldMessage { message: Some(message) } if message == HELD_MESSAGE
        )
}

/// A small deterministic generator for shuffles.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).unwrap()
    }
}

#[test]
fn probe_timelines_show_their_waits_in_any_arrival_order() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut failures = Vec::new();
    for (scenario, checks) in SCENARIOS {
        let events = events(scenario);
        for &(at_ms, want) in *checks {
            let prefix: Vec<SessionEvent> = events
                .iter()
                .filter(|(t_ms, _)| *t_ms <= at_ms)
                .map(|(_, event)| event.clone())
                .collect();
            let Some(in_order) = replay(&prefix) else {
                failures.push(format!("{scenario} @{at_ms}: no events"));
                continue;
            };
            if let Some(problem) = mismatch(&in_order, want) {
                failures.push(format!("{scenario} @{at_ms}: {problem}"));
            }
            for _ in 0..50 {
                let mut shuffled = prefix.clone();
                for i in (1..shuffled.len()).rev() {
                    shuffled.swap(i, rng.below(i + 1));
                }
                let state = replay(&shuffled).unwrap();
                if observable(&state) != observable(&in_order) {
                    failures.push(format!(
                        "{scenario} @{at_ms}: arrival order changed the state: {:#?} vs {:#?}",
                        observable(&state),
                        observable(&in_order)
                    ));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn answering_unreminded_prompts_never_closes_one_still_open() {
    // HKH-9: every prompt the probes left open past 6 s got its reminder, so answering the
    // prompts with no reminder after the grace changes no checkpoint: each still shows what the
    // scenario shows.
    let mut failures = Vec::new();
    for (scenario, checks) in SCENARIOS {
        let events = events(scenario);
        for &(at_ms, want) in *checks {
            let mut prefix: Vec<SessionEvent> = events
                .iter()
                .filter(|(t_ms, _)| *t_ms <= at_ms)
                .map(|(_, event)| event.clone())
                .collect();
            let now = Timestamp::from_micros(START_US + at_ms * 1000);
            let state = replay(&prefix).unwrap();
            prefix.extend(nakama_core::answered::answers(
                &state,
                now,
                nakama_core::answered::GRACE,
            ));
            let answered = replay(&prefix).unwrap();
            if let Some(problem) = mismatch(&answered, want) {
                failures.push(format!("{scenario} @{at_ms}: {problem}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The status just before `at_ms` (ms), with the prompts that got no reminder answered then, or
/// not.
fn status_before(events: &[(u64, SessionEvent)], at_ms: u64, answer: bool) -> Status {
    let mut prefix: Vec<SessionEvent> = events
        .iter()
        .filter(|(t_ms, _)| *t_ms < at_ms)
        .map(|(_, event)| event.clone())
        .collect();
    if answer {
        let now = Timestamp::from_micros(START_US + (at_ms - 1) * 1000);
        let state = replay(&prefix).unwrap();
        prefix.extend(nakama_core::answered::answers(
            &state,
            now,
            nakama_core::answered::GRACE,
        ));
    }
    replay(&prefix).unwrap().status()
}

#[test]
fn a_denied_or_dismissed_prompt_is_closed_after_the_grace() {
    // HKH-P1: Deny and Esc fire no hook, and these prompts got no reminder, so they read Needs
    // you until the next prompt, 13 to 75 s later. Answered after the grace, they do not.
    for (scenario, request_ms, next_prompt_ms) in [
        ("hkh-p1/cli-esc", 11_837, 86_552),
        ("hkh-p1/desktop-deny", 2_213, 15_273),
        ("hkh-p1/desktop-esc", 4_349, 24_393),
    ] {
        let events = events(scenario);
        assert!(
            events.iter().any(|(t_ms, _)| *t_ms == next_prompt_ms),
            "{scenario}: no hook at {next_prompt_ms}"
        );
        assert_eq!(
            status_before(&events, next_prompt_ms, false),
            Status::NeedsYou,
            "{scenario} unanswered"
        );
        assert_ne!(
            status_before(&events, next_prompt_ms, true),
            Status::NeedsYou,
            "{scenario} answered"
        );
        // Before the grace, it still waits.
        assert_eq!(
            status_before(&events, request_ms + 7_900, true),
            Status::NeedsYou,
            "{scenario} within the grace"
        );
    }

    // A prompt still open at 6 s got its reminder, and is never answered.
    let events = events("hkh-p1/cli-allow-after-wait");
    assert_eq!(status_before(&events, 21_925, true), Status::NeedsYou);
}

#[test]
fn every_scenario_is_checked() {
    let mut missing = Vec::new();
    for probe in ["hkh-p1", "hkh-p1b", "hkh-p2", "rpl-p2"] {
        for entry in fs::read_dir(timelines_dir().join(probe)).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let scenario = format!("{probe}/{}", name.trim_end_matches(".jsonl"));
            if !SCENARIOS.iter().any(|(checked, _)| *checked == scenario) {
                missing.push(scenario);
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// The running sub-agents' ids after the hook runs up to `at_ms`.
fn subagents_at(events: &[(u64, SessionEvent)], at_ms: u64) -> Vec<String> {
    let prefix: Vec<SessionEvent> = events
        .iter()
        .filter(|(t_ms, _)| *t_ms <= at_ms)
        .map(|(_, event)| event.clone())
        .collect();
    replay(&prefix).map_or_else(Vec::new, |state| {
        state
            .running_subagents()
            .into_iter()
            .map(|agent| agent.agent_id)
            .collect()
    })
}

#[test]
fn a_background_sub_agent_runs_after_the_turn_until_it_stops() {
    // HKH-P1b S4: `SubagentStart`, then the main `Stop` listing it, then its own calls and its
    // `SubagentStop`, then Claude Code's `<task-notification>` turn.
    for (scenario, started, turn_end, stopped, next_turn_end, agent) in [
        (
            "hkh-p1b/cli-subagent",
            3620,
            5799,
            15089,
            17330,
            "agent0000000004",
        ),
        (
            "hkh-p1b/desktop-subagent",
            1955,
            3252,
            11880,
            13124,
            "agent0000000002",
        ),
    ] {
        let events = events(scenario);
        assert!(subagents_at(&events, started - 1).is_empty(), "{scenario}");
        assert_eq!(subagents_at(&events, started), [agent], "{scenario}");
        assert_eq!(subagents_at(&events, turn_end), [agent], "{scenario}");
        assert_eq!(subagents_at(&events, stopped - 1), [agent], "{scenario}");
        assert!(subagents_at(&events, stopped).is_empty(), "{scenario}");
        assert!(
            subagents_at(&events, next_turn_end).is_empty(),
            "{scenario}"
        );

        // A lost `SubagentStop`: the next `Stop`, which no longer lists it, ends it.
        let lost: Vec<_> = events
            .iter()
            .filter(|(t_ms, _)| *t_ms != stopped)
            .cloned()
            .collect();
        assert_eq!(subagents_at(&lost, stopped), [agent], "{scenario}");
        assert!(subagents_at(&lost, next_turn_end).is_empty(), "{scenario}");
    }
}

#[test]
fn a_compaction_adds_no_sub_agent_and_sends_only_session_facts() {
    for scenario in [
        "hkh-p1b/cli-compact-manual",
        "hkh-p1b/desktop-compact-manual",
        "hkh-p1b/cli-auto-compact",
    ] {
        let events = events(scenario);
        assert!(subagents_at(&events, u64::MAX).is_empty(), "{scenario}");
        if scenario.contains("manual") {
            assert!(
                events.iter().all(|(_, event)| matches!(
                    &event.body,
                    nakama_schema::EventBody::SessionUpdated(body) if body.subagent.is_none()
                )),
                "{scenario}: {events:#?}"
            );
        }
    }
}

#[test]
fn a_permission_stamped_before_its_call_shows_the_same_waits() {
    // `PreToolUse` is async: its helper can be stamped after `PermissionRequest`'s (seen in 3 of
    // 150 runs under load). Every checkpoint shows the same status and kind of wait.
    let mut failures = Vec::new();
    for (scenario, checks) in SCENARIOS {
        let events = events_stamped(scenario, true);
        for &(at_ms, want) in *checks {
            let prefix: Vec<SessionEvent> = events
                .iter()
                .filter(|(t_ms, _)| *t_ms <= at_ms)
                .map(|(_, event)| event.clone())
                .collect();
            let state = replay(&prefix).unwrap();
            let attentions = state.attentions();
            let ok = match want {
                Idle | Failed => state.status() == Status::Idle,
                Working => state.status() == Status::Working,
                Permission { agent, .. } => {
                    state.status() == Status::NeedsYou
                        && attentions.len() == 1
                        && attentions[0].tool_use_id.is_some()
                        && attentions[0].agent_id.is_some() == agent
                }
                Question { origin, .. } => {
                    state.status() == Status::NeedsYou
                        && attentions.len() == 1
                        && matches!(
                            &attentions[0].request,
                            AttentionRequest::Question { origin: asked, .. } if *asked == origin
                        )
                }
                Held { .. } => {
                    state.status() == Status::NeedsYou
                        && attentions.len() == 1
                        && is_held(&attentions[0])
                }
            };
            if !ok {
                failures.push(format!(
                    "{scenario} @{at_ms}: want {want:?}, got {:?} {attentions:#?}",
                    state.status()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn desktops_plan_is_stored() {
    // HKH-P2 B1: `update_plan` with two steps, the first in progress (PRD 04 AC-6).
    let events: Vec<_> = events("hkh-p2/desktop-wrap-up-question")
        .into_iter()
        .map(|(_, event)| event)
        .collect();
    let state = replay(&events).unwrap();
    let plan = state.facts().current_plan().expect("a plan");
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.progress(), (0, 2));
}

#[test]
fn a_held_message_never_joins_or_closes_a_permission_wait() {
    // PRD 09 AC-8: a held-message reminder (RPL-P2) arrives while a permission prompt is open
    // (HKH-P1 `cli-allow-after-wait`: asked at 1279, reminded at 7306, allowed at 21925). It is a
    // wait of its own: the permission stays open and tied to its call, its own reminder still
    // joins it, so Nakama never answers it as unreminded (HKH-9), and the call finishing closes
    // both.
    let scenario = "hkh-p1/cli-allow-after-wait";
    let text = fs::read_to_string(timelines_dir().join(format!("{scenario}.jsonl"))).unwrap();
    let mut reminder: Value = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["payload"]["notification_type"] == "permission_prompt")
        .unwrap();
    reminder["t_ms"] = 3000.into();
    reminder["payload"]["message"] = HELD_MESSAGE.into();
    let events = events_with(scenario, false, &[reminder]);

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut failures = Vec::new();
    for at_ms in [3000, 7306, 21924, 21925] {
        let prefix: Vec<SessionEvent> = events
            .iter()
            .filter(|(t_ms, _)| *t_ms <= at_ms)
            .map(|(_, event)| event.clone())
            .collect();
        let state = replay(&prefix).unwrap();
        let attentions = state.attentions();
        let ok = if at_ms < 21925 {
            state.status() == Status::NeedsYou
                && attentions.len() == 2
                && is_permission_at(&attentions[0], 1279)
                && is_held(&attentions[1])
                && attentions[1].since() == Timestamp::from_micros(START_US + 3_000_000)
                && (at_ms < 7306 || state.unreminded_permissions().is_empty())
        } else {
            state.status() == Status::Working
        };
        if !ok {
            failures.push(format!("@{at_ms}: {:?} {attentions:#?}", state.status()));
        }
        for _ in 0..50 {
            let mut shuffled = prefix.clone();
            for i in (1..shuffled.len()).rev() {
                shuffled.swap(i, rng.below(i + 1));
            }
            if observable(&replay(&shuffled).unwrap()) != observable(&state) {
                failures.push(format!("@{at_ms}: arrival order changed the state"));
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Whether `attention` is the permission asked at `since_ms`, tied to its call.
fn is_permission_at(attention: &nakama_core::reducer::Attention, since_ms: u64) -> bool {
    attention.since() == Timestamp::from_micros(START_US + since_ms * 1000)
        && attention.tool_use_id.is_some()
        && matches!(
            &attention.request,
            AttentionRequest::Permission {
                tool_name: Some(_),
                ..
            }
        )
}
