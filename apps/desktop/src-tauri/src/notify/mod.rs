//! Notifications (PRD 06 FR-6 to FR-8): one native notification when a session starts waiting on
//! the user, which opens that session when clicked.
//!
//! - **From the reducer's attentions.** The change events the webview and the menu bar get carry
//!   each session's open attentions; [`rules`] decides from them what to post and withdraw (one
//!   notification per wait, never twice, none for Idle or ignored sessions, quiet while the window
//!   has focus; spec questions Q55 and Q56). Nothing here works out Needs you on its own.
//! - **`UNUserNotificationCenter`** (SHL-P1), behind [`Center`] so the rules and the commands test
//!   without macOS. The request identifier is the wait's id, so posting a wait again replaces it;
//!   the thread identifier is the session, which groups its notifications.
//! - **Bundle only.** Outside an `.app` bundle with a bundle identifier (`pnpm tauri dev`) the
//!   notification center aborts the process, so there is no center there, and
//!   [`NotificationPermission::Unavailable`] says why.
//! - **Clicks.** A click opens the window and keeps the session to open
//!   ([`take_opened_session`]); [`NotificationOpened`] tells a running webview to take it, and a
//!   webview that loads later (a click that launched Nakama) takes it as it starts. The delegate
//!   is set in `setup()`, so a click that launches Nakama is delivered (SHL-P1: 0.26 s after
//!   launch). macOS sends `Reopen` too; opening the window is idempotent.
//! - **Permission** (FR-8, Q43). Nakama does not ask on its own until onboarding (M5) does:
//!   Settings › Notifications shows [`notifications_status`], requests it
//!   ([`notifications_request`]) and opens System Settings › Notifications
//!   ([`notifications_open_settings`]), since the system prompt may never appear (SHL-P1).

pub mod rules;

#[cfg(target_os = "macos")]
mod center;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use nakama_schema::{SessionKey, Timestamp};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;
use tokio::sync::oneshot;

use crate::sessions::{SessionReader, SessionsChanged};
use rules::{Action, Notice, Rules};

/// Whether Nakama may post notifications, for Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPermission {
    /// Allowed (including macOS's provisional and ephemeral kinds).
    Allowed,
    /// Turned off in System Settings, or refused.
    Denied,
    /// Not asked yet.
    NotDetermined,
    /// This build has no notification center: it does not run from an `.app` bundle.
    Unavailable,
}

/// The notification center: `UNUserNotificationCenter` in the app, a fake in tests. Answers come
/// through callbacks, on any thread.
pub trait Center: Send + Sync {
    /// Posts `notice`, replacing one with the same request identifier.
    fn post(&self, notice: &Notice);
    /// Withdraws the notifications with these request identifiers, delivered or pending.
    fn withdraw(&self, ids: &[String]);
    /// The request identifiers of the notifications Notification Center holds.
    fn delivered(&self, then: Box<dyn FnOnce(Vec<String>) + Send>);
    /// Whether notifications are allowed.
    fn permission(&self, then: Box<dyn FnOnce(NotificationPermission) + Send>);
    /// Asks for permission; macOS may show its dialog, or not (SHL-P1). Calls `then` once it
    /// answered, with its error in words, if any.
    fn request(&self, then: Box<dyn FnOnce(Option<String>) + Send>);
    /// Opens System Settings › Notifications.
    fn open_settings(&self);
}

/// A notification was clicked: the webview opens the session [`take_opened_session`] hands it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct NotificationOpened {
    /// The session the notification was about.
    pub session: SessionKey,
}

/// The notifications' state, kept in Tauri's state.
pub struct Notifications {
    rules: Mutex<Rules>,
    /// Whether the main window has focus.
    focused: AtomicBool,
    /// Set once, in [`install`], after this state is managed, so a click that arrives as the
    /// delegate is set finds it. Never set outside an `.app` bundle.
    center: OnceLock<Arc<dyn Center>>,
    /// The session a click asked to open, until the webview takes it.
    opened: Mutex<Option<SessionKey>>,
}

impl std::fmt::Debug for Notifications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notifications")
            .field("focused", &self.focused)
            .field("center", &self.center.get().map(|_| "center"))
            .finish_non_exhaustive()
    }
}

impl Notifications {
    /// Notifications for an app that started at `started`, posted through `center`.
    #[must_use]
    pub fn new(started: Timestamp, center: Option<Arc<dyn Center>>) -> Self {
        let notifications = Self {
            rules: Mutex::new(Rules::new(started)),
            focused: AtomicBool::new(false),
            center: OnceLock::new(),
            opened: Mutex::new(None),
        };
        if let Some(center) = center {
            notifications.set_center(center);
        }
        notifications
    }

    /// Sets the center; the first one set stays.
    fn set_center(&self, center: Arc<dyn Center>) {
        if self.center.set(center).is_err() {
            tracing::warn!("the notification center was already set");
        }
    }

    fn apply(&self, actions: Vec<Action>) {
        let Some(center) = self.center.get() else {
            return;
        };
        for action in actions {
            match action {
                Action::Post(notice) => {
                    tracing::info!(id = %notice.id, "posting a notification");
                    center.post(&notice);
                }
                Action::Withdraw(ids) => {
                    tracing::info!(count = ids.len(), "withdrawing notifications");
                    center.withdraw(&ids);
                }
            }
        }
    }

    fn rules(&self) -> std::sync::MutexGuard<'_, Rules> {
        self.rules.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies a change event.
    pub fn changed(&self, changed: &SessionsChanged) {
        let focused = self.focused.load(Ordering::Acquire);
        let actions = self.rules().changed(changed, focused);
        self.apply(actions);
    }

    /// Applies retention's deletes.
    pub fn removed(&self, keys: &[SessionKey]) {
        let actions = self.rules().removed(keys);
        self.apply(actions);
    }

    /// Records whether the main window has focus.
    pub fn set_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Release);
    }

    /// Keeps `session` for the webview to open.
    pub fn open(&self, session: SessionKey) {
        *self.opened.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
    }

    /// Hands the session a click asked to open, once.
    pub fn take_opened(&self) -> Option<SessionKey> {
        self.opened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// Sets up notifications: the center and its delegate when the app runs from an `.app` bundle.
/// Call it in `setup()`, so a click that launched Nakama is delivered.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    // First, so a click delivered as soon as the delegate is set finds it.
    app.manage(Notifications::new(Timestamp::now(), None));
    #[cfg(target_os = "macos")]
    if crate::macos::in_app_bundle() && crate::macos::has_bundle_identifier() {
        let handle = app.clone();
        let center = Arc::new(center::NotificationCenter::install(move |session| {
            clicked(&handle, session);
        }));
        center.permission(Box::new(|permission| {
            tracing::info!(?permission, "notification permission at launch");
        }));
        app.state::<Notifications>().set_center(center);
        return;
    }
    tracing::info!("notifications are off: this build does not run from an app bundle");
}

/// A notification about `session` was clicked: opens the window on it.
pub fn clicked<R: Runtime>(app: &AppHandle<R>, session: SessionKey) {
    if let Some(notifications) = app.try_state::<Notifications>() {
        notifications.open(session.clone());
    }
    crate::window::open(app);
    if let Err(error) = (NotificationOpened { session }).emit(app) {
        tracing::warn!(%error, "could not send notification_opened to the webview");
    }
}

/// Applies a change event. Does nothing before [`install`].
pub fn sessions_changed<R: Runtime>(app: &AppHandle<R>, changed: &SessionsChanged) {
    if let Some(notifications) = app.try_state::<Notifications>() {
        notifications.changed(changed);
    }
}

/// Withdraws the notifications of sessions retention deleted.
pub fn sessions_removed<R: Runtime>(app: &AppHandle<R>, keys: &[SessionKey]) {
    if let Some(notifications) = app.try_state::<Notifications>() {
        notifications.removed(keys);
    }
}

/// Records the main window's focus, from its window events.
pub fn focus_changed<R: Runtime>(app: &AppHandle<R>, focused: bool) {
    if let Some(notifications) = app.try_state::<Notifications>() {
        notifications.set_focused(focused);
    }
}

/// Takes one listing of `reader` and what Notification Center still holds from an earlier run,
/// on the async runtime: notifications whose wait is still open are kept, the rest withdrawn.
pub fn restore_from<R: Runtime>(app: &AppHandle<R>, reader: SessionReader) {
    let Some(center) = app
        .try_state::<Notifications>()
        .and_then(|notifications| notifications.center.get().cloned())
    else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (send, delivered) = oneshot::channel();
        center.delivered(Box::new(move |ids| {
            let _ = send.send(ids);
        }));
        let (sessions, delivered) = (reader.visible_summaries().await, delivered.await);
        let (Ok(sessions), Ok(delivered)) = (sessions, delivered) else {
            tracing::warn!("could not read the sessions or notifications left from the last run");
            return;
        };
        if let Some(notifications) = app.try_state::<Notifications>() {
            let actions = notifications.rules().restored(&sessions, &delivered);
            notifications.apply(actions);
        }
    });
}

fn center(notifications: &Notifications) -> Option<Arc<dyn Center>> {
    notifications.center.get().cloned()
}

async fn read_permission(center: &Arc<dyn Center>) -> NotificationPermission {
    let (send, answer) = oneshot::channel();
    center.permission(Box::new(move |permission| {
        let _ = send.send(permission);
    }));
    answer
        .await
        .unwrap_or(NotificationPermission::NotDetermined)
}

/// Whether Nakama may post notifications (FR-8).
#[tauri::command]
#[specta::specta]
pub async fn notifications_status(
    notifications: State<'_, Notifications>,
) -> Result<NotificationPermission, ()> {
    Ok(match center(&notifications) {
        Some(center) => read_permission(&center).await,
        None => NotificationPermission::Unavailable,
    })
}

/// Asks macOS for permission, then reports it. The system prompt may not appear (SHL-P1): when the
/// answer is still not allowed, Settings offers [`notifications_open_settings`].
#[tauri::command]
#[specta::specta]
pub async fn notifications_request(
    notifications: State<'_, Notifications>,
) -> Result<NotificationPermission, ()> {
    let Some(center) = center(&notifications) else {
        return Ok(NotificationPermission::Unavailable);
    };
    let (send, answer) = oneshot::channel();
    center.request(Box::new(move |error| {
        let _ = send.send(error);
    }));
    if let Ok(Some(error)) = answer.await {
        tracing::info!(%error, "the notification permission request was refused");
    }
    Ok(read_permission(&center).await)
}

/// Opens System Settings › Notifications.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn notifications_open_settings(notifications: State<'_, Notifications>) {
    if let Some(center) = center(&notifications) {
        center.open_settings();
    }
}

/// The session a notification click asked to open, once; `null` when there is none.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn take_opened_session(notifications: State<'_, Notifications>) -> Option<SessionKey> {
    notifications.take_opened()
}

#[cfg(test)]
mod tests;
