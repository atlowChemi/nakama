use nakama_schema::{AttentionOption, EventKind};

use super::*;
use crate::sessions::ProjectLocation;

/// When the app started in these tests.
const STARTED: u64 = 1_000;

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn permission(tool: &str, summary: &str) -> AttentionRequest {
    AttentionRequest::Permission {
        tool_name: Some(tool.to_owned()),
        summary: Some(summary.to_owned()),
        message: None,
    }
}

fn question(origin: QuestionOrigin, text: &str) -> AttentionRequest {
    AttentionRequest::Question {
        origin,
        question: text.to_owned(),
        options: vec![AttentionOption {
            label: "Yes".to_owned(),
            description: None,
        }],
        multi_select: false,
    }
}

fn wait(since: u64) -> Attention {
    Attention {
        request: permission("Bash", "cargo test"),
        since: Timestamp::from_micros(since),
        agent_id: None,
        mcp_server: None,
    }
}

fn agent_wait(agent: &str, since: u64) -> Attention {
    Attention {
        agent_id: Some(agent.to_owned()),
        ..wait(since)
    }
}

fn session(id: &str, status: SessionStatus, attentions: Vec<Attention>) -> SessionSummary {
    SessionSummary {
        key: key(id),
        status,
        status_since: Timestamp::from_micros(1),
        title: Some(format!("Session {id}")),
        cwd: None,
        project_dir: None,
        start_cwd: None,
        project: Some(ProjectLocation {
            key: "/repos/app".to_owned(),
            path: "/repos/app".to_owned(),
            worktree: None,
        }),
        tool: None,
        launcher: None,
        parent: None,
        running_tool: None,
        attention: attentions.first().cloned(),
        attentions,
        plan: None,
        error: None,
        end_reason: None,
        last_prompt_preview: None,
        last_message_preview: None,
        first_event_at: Timestamp::from_micros(1),
        last_event_at: Timestamp::from_micros(1),
        last_event_kind: EventKind::AttentionRequested,
    }
}

fn waiting(id: &str, attentions: Vec<Attention>) -> SessionSummary {
    session(id, SessionStatus::NeedsYou, attentions)
}

fn changed(sessions: Vec<SessionSummary>) -> SessionsChanged {
    SessionsChanged {
        sessions,
        hidden: Vec::new(),
    }
}

fn rules() -> Rules {
    Rules::new(Timestamp::from_micros(STARTED))
}

/// The request identifiers posted by `actions`.
fn posted(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Post(notice) => Some(notice.id.clone()),
            Action::Withdraw(_) => None,
        })
        .collect()
}

/// The request identifiers withdrawn by `actions`.
fn withdrawn(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .flat_map(|action| match action {
            Action::Withdraw(ids) => ids.clone(),
            Action::Post(_) => Vec::new(),
        })
        .collect()
}

fn id(session: &str, agent: Option<&str>, since: u64) -> String {
    wait_id(&key(session), agent, Timestamp::from_micros(since))
}

#[test]
fn a_new_wait_posts_one_notification() {
    let mut rules = rules();
    let actions = rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    assert_eq!(posted(&actions), [id("a", None, 2_000)]);
    assert!(withdrawn(&actions).is_empty());
    let Action::Post(notice) = &actions[0] else {
        panic!("expected a post");
    };
    assert_eq!(notice.thread, "claude-code:a");
    assert_eq!(notice.id, "claude-code:a//2000");
    assert_eq!(notice.session, key("a"));
}

#[test]
fn the_same_wait_never_posts_twice() {
    let mut rules = rules();
    let first = rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    assert_eq!(posted(&first).len(), 1);
    // Every later change of the session while the same wait is open: nothing more.
    for _ in 0..5 {
        assert_eq!(
            rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false),
            []
        );
    }
}

#[test]
fn a_reminder_of_an_open_wait_posts_nothing() {
    // The reducer joins a reminder (`Notification` `permission_prompt`) to the wait it reminds
    // of, so the session's attention keeps its `since`: the change it causes posts nothing.
    let mut rules = rules();
    rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    let mut reminded = waiting("a", vec![wait(2_000)]);
    reminded.last_event_at = Timestamp::from_micros(62_000);
    assert_eq!(rules.changed(&changed(vec![reminded]), false), []);
}

#[test]
fn a_wait_whose_since_moves_earlier_is_not_announced_again() {
    // A late first request moves the wait's start earlier: the same wait, not a new one.
    let mut rules = rules();
    rules.changed(&changed(vec![waiting("a", vec![wait(2_500)])]), false);
    let actions = rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    assert!(posted(&actions).is_empty());
    // The posted one is taken back; its wait is now known by its earlier start.
    assert_eq!(withdrawn(&actions), [id("a", None, 2_500)]);
}

#[test]
fn a_closed_wait_is_withdrawn() {
    let mut rules = rules();
    rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    let actions = rules.changed(
        &changed(vec![session("a", SessionStatus::Working, Vec::new())]),
        false,
    );
    assert_eq!(actions, [Action::Withdraw(vec![id("a", None, 2_000)])]);
    // Withdrawn once.
    assert_eq!(
        rules.changed(
            &changed(vec![session("a", SessionStatus::Idle, Vec::new())]),
            false
        ),
        []
    );
}

#[test]
fn the_next_wait_of_the_same_agent_posts_and_replaces_the_last() {
    let mut rules = rules();
    rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    rules.changed(
        &changed(vec![session("a", SessionStatus::Working, Vec::new())]),
        false,
    );
    // The agent asks again: a new wait.
    let actions = rules.changed(&changed(vec![waiting("a", vec![wait(3_000)])]), false);
    assert_eq!(posted(&actions), [id("a", None, 3_000)]);
    // And a newer wait that supersedes an open one withdraws it.
    let actions = rules.changed(&changed(vec![waiting("a", vec![wait(4_000)])]), false);
    assert_eq!(withdrawn(&actions), [id("a", None, 3_000)]);
    assert_eq!(posted(&actions), [id("a", None, 4_000)]);
}

#[test]
fn the_main_agent_and_a_sub_agent_each_post_once() {
    let mut rules = rules();
    let actions = rules.changed(
        &changed(vec![waiting(
            "a",
            vec![wait(2_000), agent_wait("sub", 2_100)],
        )]),
        false,
    );
    assert_eq!(
        posted(&actions),
        [id("a", None, 2_000), id("a", Some("sub"), 2_100)]
    );
    // The main agent's wait closes; the sub-agent's stays and is not posted again.
    let actions = rules.changed(
        &changed(vec![waiting("a", vec![agent_wait("sub", 2_100)])]),
        false,
    );
    assert_eq!(actions, [Action::Withdraw(vec![id("a", None, 2_000)])]);
}

#[test]
fn idle_working_and_ended_never_notify() {
    let mut rules = rules();
    for status in [
        SessionStatus::Idle,
        SessionStatus::Working,
        SessionStatus::Ended,
    ] {
        // Even with an attention left over, only Needs you counts.
        let actions = rules.changed(
            &changed(vec![session("a", status, vec![wait(2_000)])]),
            false,
        );
        assert_eq!(actions, [], "{status:?}");
    }
}

#[test]
fn a_wait_that_starts_while_the_window_is_focused_is_not_posted_later() {
    let mut rules = rules();
    assert_eq!(
        rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), true),
        []
    );
    // The window loses focus while the same wait is open: still nothing.
    assert_eq!(
        rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false),
        []
    );
    // Nor is anything withdrawn when it closes, since nothing was posted.
    assert_eq!(
        rules.changed(
            &changed(vec![session("a", SessionStatus::Working, Vec::new())]),
            false
        ),
        []
    );
    // The next wait, with the window in the background, posts.
    let actions = rules.changed(&changed(vec![waiting("a", vec![wait(3_000)])]), false);
    assert_eq!(posted(&actions), [id("a", None, 3_000)]);
}

#[test]
fn a_wait_older_than_the_app_is_not_announced() {
    let mut rules = rules();
    // Reported in the session's first change after launch, but asked before it.
    assert_eq!(
        rules.changed(&changed(vec![waiting("a", vec![wait(STARTED - 1)])]), false),
        []
    );
    // One asked at launch is.
    let actions = rules.changed(&changed(vec![waiting("b", vec![wait(STARTED)])]), false);
    assert_eq!(posted(&actions), [id("b", None, STARTED)]);
}

#[test]
fn hidden_and_deleted_sessions_are_withdrawn_and_not_announced_again() {
    let mut rules = rules();
    rules.changed(
        &changed(vec![
            waiting("a", vec![wait(2_000)]),
            waiting("b", vec![wait(2_000)]),
        ]),
        false,
    );
    // The ignore list hides `a`.
    let actions = rules.changed(
        &SessionsChanged {
            sessions: Vec::new(),
            hidden: vec![key("a")],
        },
        false,
    );
    assert_eq!(actions, [Action::Withdraw(vec![id("a", None, 2_000)])]);
    // Shown again with the same wait: not announced again.
    assert_eq!(
        rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false),
        []
    );
    // Retention deletes `b`.
    assert_eq!(
        rules.removed(&[key("b"), key("never-posted")]),
        [Action::Withdraw(vec![id("b", None, 2_000)])]
    );
    assert_eq!(rules.removed(&[key("b")]), []);
}

#[test]
fn an_ignored_session_never_posts() {
    // Ignored sessions reach the rules only by key, under `hidden`.
    let mut rules = rules();
    let actions = rules.changed(
        &SessionsChanged {
            sessions: Vec::new(),
            hidden: vec![key("ignored")],
        },
        false,
    );
    assert_eq!(actions, []);
}

#[test]
fn the_startup_listing_keeps_open_waits_and_withdraws_the_rest() {
    let mut rules = rules();
    // A wait that started before launch: marked, never announced.
    let listing = [
        waiting("a", vec![wait(500)]),
        session("b", SessionStatus::Idle, Vec::new()),
    ];
    let delivered = [
        id("a", None, 500),
        id("b", None, 400),
        id("gone", None, 300),
    ];
    assert_eq!(
        rules.restored(&listing, &delivered),
        [Action::Withdraw(vec![
            id("b", None, 400),
            id("gone", None, 300)
        ])]
    );
    assert_eq!(
        rules.changed(&changed(vec![waiting("a", vec![wait(500)])]), false),
        []
    );
    // The kept one is withdrawn when its wait closes.
    assert_eq!(
        rules.changed(
            &changed(vec![session("a", SessionStatus::Working, Vec::new())]),
            false
        ),
        [Action::Withdraw(vec![id("a", None, 500)])]
    );
}

#[test]
fn the_startup_listing_leaves_this_runs_own_notifications() {
    let mut rules = rules();
    // A change event came before the listing, and posted.
    rules.changed(&changed(vec![waiting("a", vec![wait(2_000)])]), false);
    // The listing was read before that wait, so it does not show it.
    assert_eq!(rules.restored(&[], &[id("a", None, 2_000)]), []);
    // It is still withdrawn when it closes.
    assert_eq!(
        withdrawn(&rules.changed(
            &changed(vec![session("a", SessionStatus::Idle, Vec::new())]),
            false
        )),
        [id("a", None, 2_000)]
    );
}

#[test]
fn marks_stay_bounded() {
    let mut rules = rules();
    for n in 0..(MAX_MARKS as u64 + 10) {
        let id = format!("s{n}");
        rules.changed(&changed(vec![waiting(&id, vec![wait(STARTED + n)])]), true);
    }
    assert!(rules.marks() <= MAX_MARKS);
    // The newest are kept: their waits are not announced again.
    let newest = format!("s{}", MAX_MARKS + 9);
    assert_eq!(
        rules.changed(
            &changed(vec![waiting(
                &newest,
                vec![wait(STARTED + MAX_MARKS as u64 + 9)]
            )]),
            false
        ),
        []
    );
}

#[test]
fn the_notice_names_the_session_and_the_ask() {
    let session = waiting("a", vec![wait(2_000)]);
    let notice = notice(&session, &session.attentions[0]);
    assert_eq!(notice.title, "Session a");
    assert_eq!(notice.subtitle.as_deref(), Some("app"));
    assert_eq!(notice.body, "Permission for Bash: cargo test");

    // No title: the project folder's name, with no subtitle.
    let mut untitled = waiting("a", vec![wait(2_000)]);
    untitled.title = Some("  ".to_owned());
    let notice = super::notice(&untitled, &untitled.attentions[0]);
    assert_eq!((notice.title.as_str(), notice.subtitle), ("app", None));

    // Neither: as Home calls it.
    untitled.project = None;
    let notice = super::notice(&untitled, &untitled.attentions[0]);
    assert_eq!(notice.title, UNTITLED);
}

#[test]
fn the_ask_says_what_the_session_waits_on() {
    let ask_for = |request: AttentionRequest, agent: Option<&str>, server: Option<&str>| {
        ask(&Attention {
            request,
            since: Timestamp::from_micros(1),
            agent_id: agent.map(str::to_owned),
            mcp_server: server.map(str::to_owned),
        })
    };
    assert_eq!(
        ask_for(permission("Edit", "src/main.rs"), None, None),
        "Permission for Edit: src/main.rs"
    );
    assert_eq!(
        ask_for(
            AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: None,
                message: None,
            },
            None,
            None
        ),
        "Permission for Bash"
    );
    assert_eq!(
        ask_for(
            AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: Some("Claude needs your permission to use Bash".to_owned()),
            },
            None,
            None
        ),
        "Claude needs your permission to use Bash"
    );
    assert_eq!(
        ask_for(
            AttentionRequest::Permission {
                tool_name: None,
                summary: None,
                message: None,
            },
            None,
            None
        ),
        "Asks for permission"
    );
    assert_eq!(
        ask_for(
            question(QuestionOrigin::AskUserQuestion, "Which name?"),
            None,
            None
        ),
        "Which name?"
    );
    assert_eq!(
        ask_for(question(QuestionOrigin::EndOfTurn, "  "), None, None),
        "Asked a question"
    );
    assert_eq!(
        ask_for(
            question(QuestionOrigin::McpElicitation, "Pick a board"),
            None,
            Some("linear")
        ),
        "linear: Pick a board"
    );
    assert_eq!(
        ask_for(permission("Bash", "ls"), Some("agent-1"), None),
        "Sub-agent · Permission for Bash: ls"
    );
}

#[test]
fn long_text_is_clipped_on_one_line() {
    let long = "word ".repeat(100);
    let body = ask(&Attention {
        request: question(
            QuestionOrigin::AskUserQuestion,
            &format!("Line one\n\n{long}"),
        ),
        since: Timestamp::from_micros(1),
        agent_id: None,
        mcp_server: None,
    });
    assert!(body.chars().count() <= MAX_BODY);
    assert!(body.starts_with("Line one word"));
    assert!(body.ends_with('…'));
    // Multi-byte characters are never split.
    assert_eq!(clip(&"é".repeat(10), 5), "éééé…");
    assert_eq!(clip("short", 5), "short");
}

#[test]
fn sources_read_back_by_name() {
    for source in [Source::ClaudeCode, Source::OpenCode] {
        assert_eq!(source_named(source_name(source)), Some(source));
        // The name the session routes use is serde's.
        assert_eq!(
            serde_json::to_value(source).unwrap(),
            serde_json::Value::String(source_name(source).to_owned())
        );
    }
    assert_eq!(source_named("other"), None);
}

#[test]
fn a_thread_names_its_session() {
    // Session ids may hold a colon; the source never does.
    for id in ["a", "local_1:2"] {
        assert_eq!(session_for_thread(&thread_id(&key(id))), Some(key(id)));
    }
    assert_eq!(session_for_thread("claude-code:"), None);
    assert_eq!(session_for_thread("other:a"), None);
    assert_eq!(session_for_thread("no-colon"), None);
}
