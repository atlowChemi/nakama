use nakama_schema::{AttentionRequest, EventKind, Source};

use super::*;
use crate::sessions::{Attention, SessionStatus, SessionSummary};

/// A center that records what it is asked, and answers with fixed values.
#[derive(Default)]
struct FakeCenter {
    calls: Mutex<Vec<String>>,
    permission: Mutex<Option<NotificationPermission>>,
    /// The permission after a request.
    granted: Option<NotificationPermission>,
    delivered: Vec<String>,
}

impl FakeCenter {
    fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: String) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl Center for FakeCenter {
    fn post(&self, notice: &Notice) {
        self.record(format!("post {}", notice.id));
    }

    fn withdraw(&self, ids: &[String]) {
        self.record(format!("withdraw {}", ids.join(",")));
    }

    fn delivered(&self, then: Box<dyn FnOnce(Vec<String>) + Send>) {
        then(self.delivered.clone());
    }

    fn permission(&self, then: Box<dyn FnOnce(NotificationPermission) + Send>) {
        then(
            self.permission
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .unwrap_or(NotificationPermission::NotDetermined),
        );
    }

    fn request(&self, then: Box<dyn FnOnce(Option<String>) + Send>) {
        self.record("request".to_owned());
        let granted = self.granted;
        *self
            .permission
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = granted;
        then(
            (granted != Some(NotificationPermission::Allowed))
                .then(|| "Notifications are not allowed for this application".to_owned()),
        );
    }

    fn open_settings(&self) {
        self.record("open settings".to_owned());
    }
}

fn key(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn session(id: &str, since: Option<u64>) -> SessionSummary {
    let attentions: Vec<Attention> = since
        .map(|since| Attention {
            request: AttentionRequest::Permission {
                tool_name: Some("Bash".to_owned()),
                summary: Some("ls".to_owned()),
                message: None,
            },
            since: Timestamp::from_micros(since),
            agent_id: None,
            mcp_server: None,
            tool_use_id: None,
        })
        .into_iter()
        .collect();
    SessionSummary {
        key: key(id),
        status: if attentions.is_empty() {
            SessionStatus::Working
        } else {
            SessionStatus::NeedsYou
        },
        status_since: Timestamp::from_micros(1),
        title: None,
        cwd: None,
        project_dir: None,
        start_cwd: None,
        project: None,
        tool: None,
        launcher: None,
        parent: None,
        running_tool: None,
        subagents: Vec::new(),
        attention: attentions.first().cloned(),
        attentions,
        plan: None,
        plan_at: None,
        permission_mode: None,
        effort: None,
        process: None,
        transcript_path: None,
        error: None,
        end_reason: None,
        last_prompt_preview: None,
        last_message_preview: None,
        last_message_at: None,
        unread: false,
        first_event_at: Timestamp::from_micros(1),
        last_event_at: Timestamp::from_micros(1),
        last_event_kind: EventKind::AttentionRequested,
    }
}

fn changed(sessions: Vec<SessionSummary>) -> SessionsChanged {
    SessionsChanged {
        sessions,
        hidden: Vec::new(),
    }
}

fn with_center(center: &Arc<FakeCenter>) -> Notifications {
    let center: Arc<dyn Center> = Arc::<FakeCenter>::clone(center);
    Notifications::new(Timestamp::from_micros(100), Some(center))
}

#[test]
fn changes_post_and_withdraw_through_the_center() {
    let center = Arc::new(FakeCenter::default());
    let notifications = with_center(&center);
    notifications.changed(&changed(vec![session("a", Some(200))]));
    notifications.changed(&changed(vec![session("a", Some(200))]));
    notifications.changed(&changed(vec![session("a", None)]));
    notifications.changed(&changed(vec![session("b", Some(300))]));
    notifications.removed(&[key("b")]);
    assert_eq!(
        center.calls(),
        [
            "post claude-code:a//200",
            "withdraw claude-code:a//200",
            "post claude-code:b//300",
            "withdraw claude-code:b//300",
        ]
    );
}

#[test]
fn nothing_posts_while_the_window_has_focus() {
    let center = Arc::new(FakeCenter::default());
    let notifications = with_center(&center);
    notifications.set_focused(true);
    notifications.changed(&changed(vec![session("a", Some(200))]));
    notifications.set_focused(false);
    notifications.changed(&changed(vec![session("a", Some(200))]));
    assert!(center.calls().is_empty());
    notifications.changed(&changed(vec![session("b", Some(300))]));
    assert_eq!(center.calls(), ["post claude-code:b//300"]);
}

#[test]
fn without_a_center_nothing_is_posted_and_permission_is_unavailable() {
    let app = tauri::test::mock_app();
    app.manage(Notifications::new(Timestamp::from_micros(100), None));
    let state = app.state::<Notifications>();
    state.changed(&changed(vec![session("a", Some(200))]));
    let permission = tauri::async_runtime::block_on(notifications_status(app.state()));
    assert_eq!(permission, Ok(NotificationPermission::Unavailable));
    let permission = tauri::async_runtime::block_on(notifications_request(app.state()));
    assert_eq!(permission, Ok(NotificationPermission::Unavailable));
    notifications_open_settings(app.state());
}

#[test]
fn a_request_reports_the_permission_after_it() {
    let app = tauri::test::mock_app();
    let center = Arc::new(FakeCenter {
        granted: Some(NotificationPermission::Denied),
        ..FakeCenter::default()
    });
    app.manage(with_center(&center));
    assert_eq!(
        tauri::async_runtime::block_on(notifications_status(app.state())),
        Ok(NotificationPermission::NotDetermined)
    );
    // macOS refused without a dialog (SHL-P1): Settings then offers System Settings.
    assert_eq!(
        tauri::async_runtime::block_on(notifications_request(app.state())),
        Ok(NotificationPermission::Denied)
    );
    notifications_open_settings(app.state());
    assert_eq!(center.calls(), ["request", "open settings"]);

    let app = tauri::test::mock_app();
    let center = Arc::new(FakeCenter {
        granted: Some(NotificationPermission::Allowed),
        ..FakeCenter::default()
    });
    app.manage(with_center(&center));
    assert_eq!(
        tauri::async_runtime::block_on(notifications_request(app.state())),
        Ok(NotificationPermission::Allowed)
    );
}

#[test]
fn a_click_opens_the_session_as_the_popover_does_once() {
    use crate::destination::{Destination, DestinationRequested, Pending, take_destination};

    let app = tauri::test::mock_app();
    // `clicked` emits `destination_requested`, which must be mounted.
    tauri_specta::Builder::<tauri::test::MockRuntime>::new()
        .events(tauri_specta::collect_events![DestinationRequested])
        .mount_events(&app);
    app.manage(Pending::default());
    app.manage(Notifications::new(Timestamp::from_micros(100), None));
    let session = |id| Some(Destination::Session { session: key(id) });
    clicked(app.handle(), key("a"));
    assert_eq!(take_destination(app.state()), session("a"));
    assert_eq!(take_destination(app.state()), None);
    // The newest click wins.
    clicked(app.handle(), key("a"));
    clicked(app.handle(), key("b"));
    assert_eq!(take_destination(app.state()), session("b"));
}

#[test]
fn the_state_is_there_before_a_center_is_set() {
    // `install` manages the state first and sets the center after, so a click the delegate hands
    // over at once finds it.
    let center = Arc::new(FakeCenter::default());
    let notifications = Notifications::new(Timestamp::from_micros(100), None);
    notifications.changed(&changed(vec![session("a", Some(200))]));
    notifications.set_center(Arc::<FakeCenter>::clone(&center));
    notifications.changed(&changed(vec![session("b", Some(300))]));
    assert_eq!(center.calls(), ["post claude-code:b//300"]);
    // The first center set stays.
    notifications.set_center(Arc::new(FakeCenter::default()));
    notifications.changed(&changed(vec![session("c", Some(400))]));
    assert_eq!(center.calls().len(), 2);
}

#[test]
fn the_startup_tidy_withdraws_notifications_of_closed_waits() {
    let center = Arc::new(FakeCenter {
        delivered: vec![
            "claude-code:a//50".to_owned(),
            "claude-code:b//60".to_owned(),
        ],
        ..FakeCenter::default()
    });
    let notifications = with_center(&center);
    let (send, delivered) = std::sync::mpsc::channel();
    center.delivered(Box::new(move |ids| send.send(ids).unwrap()));
    let actions = notifications
        .rules()
        .restored(&[session("a", Some(50))], &delivered.recv().unwrap());
    notifications.apply(actions);
    notifications.changed(&changed(vec![session("a", None)]));
    assert_eq!(
        center.calls(),
        ["withdraw claude-code:b//60", "withdraw claude-code:a//50"]
    );
}

/// One event of session `a`, at `micros`.
fn event(micros: u64, body: nakama_schema::EventBody) -> nakama_schema::SessionEvent {
    nakama_schema::SessionEvent {
        schema_version: nakama_schema::SCHEMA_VERSION,
        id: format!("e{micros}"),
        timestamp: Timestamp::from_micros(micros),
        session: key("a"),
        tool: nakama_schema::ReportingTool::ClaudeCode,
        pid: None,
        cwd: Some("/work/app".to_owned()),
        project_dir: Some("/work/app".to_owned()),
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

#[test]
fn a_prompt_answered_without_a_reminder_withdraws_its_notification() {
    use nakama_schema::{
        AttentionRequested, AttentionResolved, EventBody, SessionStarted, ToolStarted, TurnStarted,
    };

    // Through the store and the reducer, as the app runs: Nakama's own `attention.resolved`
    // (`no_reminder`, HKH-9, Q54) closes the wait like any other close.
    let center = Arc::new(FakeCenter::default());
    let notifications = with_center(&center);
    let mut store = nakama_core::store::Store::open_in_memory().unwrap();
    let mut apply = |event: nakama_schema::SessionEvent| {
        let sessions = store
            .append(&event)
            .unwrap()
            .iter()
            .map(SessionSummary::from)
            .collect();
        notifications.changed(&changed(sessions));
    };
    apply(event(
        1_000,
        EventBody::SessionStarted(SessionStarted::default()),
    ));
    apply(event(1_100, EventBody::TurnStarted(TurnStarted::default())));
    apply(event(
        1_200,
        EventBody::ToolStarted(ToolStarted {
            tool_use_id: Some("call-1".to_owned()),
            tool_name: "Bash".to_owned(),
            ..Default::default()
        }),
    ));
    let request = AttentionRequested {
        tool_use_id: Some("call-1".to_owned()),
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("make test".to_owned()),
            message: None,
        })
    };
    apply(event(1_300, EventBody::AttentionRequested(request)));
    apply(event(
        9_300,
        EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: Some("call-1".to_owned()),
            no_reminder: true,
            ..Default::default()
        }),
    ));
    assert_eq!(
        center.calls(),
        ["post claude-code:a//1300", "withdraw claude-code:a//1300"]
    );
}
