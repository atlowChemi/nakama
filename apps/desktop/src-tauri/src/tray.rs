//! The menu bar item (PRD 06 FR-1, FR-4): a template image with the Needs you count beside it.
//!
//! - **Icon.** `icons/tray-template.png`, the app icon's drawing as a one-colour template image
//!   (rendered from `icons/tray-template.svg`), so macOS tints it for light, dark and tinted menu
//!   bars.
//! - **Count.** The item's title, in the menu bar font (SHL-P1): the number of sessions that need
//!   the user, capped at 99+ like the sidebar's badge, and no title at zero. Idle, Working and
//!   Ended never count. It comes from the same summaries the webview gets, so ignored sessions
//!   never count either: [`NeedsYou`] keeps each session's newest status from the change events,
//!   seeded by one listing at startup.
//! - **Clicks.** A left click opens the window; the popover replaces that in SHL-5. A right click
//!   shows the menu: Open Nakama, the app menu's Connect or Disconnect items (until INS-7a removes
//!   them), and Quit.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use nakama_schema::SessionKey;
use tauri::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::installer::{ConnectionState, ReviewAction, menu as connection_menu};
use crate::sessions::{SessionReader, SessionStatus, SessionSummary, SessionsChanged};

/// The tray icon's id.
const TRAY_ID: &str = "main";
const OPEN_ID: &str = "tray-open";
const QUIT_ID: &str = "tray-quit";

/// The largest count shown in full; more shows as `99+`, as the sidebar's badge does.
pub const COUNT_MAX: usize = 99;

/// Each session's newest status, as far as the menu bar cares: whether it needs the user.
#[derive(Debug, Default)]
pub struct NeedsYou {
    /// `false` for a session that is not Needs you, or that was hidden or deleted.
    sessions: HashMap<SessionKey, bool>,
}

fn needs_you(session: &SessionSummary) -> bool {
    session.status == SessionStatus::NeedsYou
}

impl NeedsYou {
    /// How many sessions need the user.
    #[must_use]
    pub fn count(&self) -> usize {
        self.sessions.values().filter(|&&needs| needs).count()
    }

    /// Takes the newest summaries from a change event, and drops the sessions it hides.
    pub fn changed(&mut self, changed: &SessionsChanged) {
        for session in &changed.sessions {
            self.sessions
                .insert(session.key.clone(), needs_you(session));
        }
        for key in &changed.hidden {
            self.sessions.insert(key.clone(), false);
        }
    }

    /// Drops sessions retention deleted.
    pub fn removed(&mut self, keys: &[SessionKey]) {
        for key in keys {
            self.sessions.insert(key.clone(), false);
        }
    }

    /// Takes the startup listing. A session a change event already reported keeps that state: the
    /// listing may have been read before that change, and every later change sends an event.
    pub fn seed(&mut self, sessions: &[SessionSummary]) {
        for session in sessions {
            self.sessions
                .entry(session.key.clone())
                .or_insert_with(|| needs_you(session));
        }
    }
}

/// The item's title for `count`: none at zero.
#[must_use]
pub fn title(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=COUNT_MAX => Some(count.to_string()),
        _ => Some(format!("{COUNT_MAX}+")),
    }
}

/// The item's tooltip for `count`.
#[must_use]
pub fn tooltip(count: usize) -> String {
    match count {
        0 => "Nakama".to_owned(),
        1 => "Nakama · 1 session needs you".to_owned(),
        _ => format!("Nakama · {count} sessions need you"),
    }
}

/// One row of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// Opens the window.
    Open,
    /// The app menu's Connect or Disconnect item.
    Connection(ReviewAction),
    /// A line between groups.
    Separator,
    /// Quits Nakama.
    Quit,
}

/// The menu for a connection `state`: Open Nakama, the Connect or Disconnect items the app menu
/// shows, and Quit.
#[must_use]
pub fn entries(state: ConnectionState) -> Vec<Entry> {
    let mut entries = vec![Entry::Open, Entry::Separator];
    entries.extend(
        connection_menu::items_for(state)
            .iter()
            .map(|&action| Entry::Connection(action)),
    );
    entries.extend([Entry::Separator, Entry::Quit]);
    entries
}

fn build_menu<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for entry in entries(state) {
        let item: Box<dyn IsMenuItem<R>> = match entry {
            Entry::Open => Box::new(MenuItem::with_id(
                app,
                OPEN_ID,
                "Open Nakama",
                true,
                None::<&str>,
            )?),
            Entry::Connection(action) => Box::new(MenuItem::with_id(
                app,
                connection_menu::id_for(action),
                connection_menu::text_for(action, state),
                true,
                None::<&str>,
            )?),
            Entry::Separator => Box::new(PredefinedMenuItem::separator(app)?),
            Entry::Quit => Box::new(MenuItem::with_id(
                app,
                QUIT_ID,
                "Quit Nakama",
                true,
                None::<&str>,
            )?),
        };
        menu.append(item.as_ref())?;
    }
    Ok(menu)
}

/// The menu bar item's state, kept in Tauri's state.
#[derive(Debug, Default)]
struct Tray {
    needs_you: Mutex<NeedsYou>,
    /// The count the item shows, so an unchanged count is not set again.
    shown: Mutex<Option<usize>>,
    /// The connection state the menu was built for.
    connection: Mutex<Option<ConnectionState>>,
}

/// Adds the menu bar item, with no count and the menu for `state`.
///
/// # Errors
///
/// A tray or menu error from Tauri.
pub fn install<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) -> tauri::Result<()> {
    let tray = Tray::default();
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tauri::include_image!("icons/tray-template.png"))
        .icon_as_template(true)
        .tooltip(tooltip(0))
        .menu(&build_menu(app, state)?)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_icon_event)
        .build(app)?;
    *tray.shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(0);
    *tray
        .connection
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(state);
    app.manage(tray);
    Ok(())
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands tray handlers an owned event"
)]
fn on_tray_icon_event<R: Runtime>(tray: &TrayIcon<R>, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        crate::window::open(tray.app_handle());
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands menu handlers an owned event"
)]
fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    // The Connect and Disconnect items carry the app menu's ids, so its handler answers them.
    match event.id().as_ref() {
        OPEN_ID => crate::window::open(app),
        // Through `ExitRequested` and `Exit`, which flush state.
        QUIT_ID => app.exit(0),
        _ => {}
    }
}

/// Updates the count after a change event. Does nothing before the item exists.
pub fn sessions_changed<R: Runtime>(app: &AppHandle<R>, changed: &SessionsChanged) {
    update(app, |needs_you| needs_you.changed(changed));
}

/// Updates the count after retention deleted sessions.
pub fn sessions_removed<R: Runtime>(app: &AppHandle<R>, keys: &[SessionKey]) {
    update(app, |needs_you| needs_you.removed(keys));
}

/// Starts the count from one listing of `reader`, on the async runtime; the change events keep it
/// current from then on.
pub fn count_from<R: Runtime>(app: &AppHandle<R>, reader: SessionReader) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match reader.list().await {
            Ok(sessions) => update(&app, |needs_you| needs_you.seed(&sessions)),
            Err(error) => tracing::warn!(?error, "could not list sessions for the menu bar count"),
        }
    });
}

fn update<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut NeedsYou)) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let count = {
        let mut needs_you = tray
            .needs_you
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        change(&mut needs_you);
        needs_you.count()
    };
    let mut shown = tray.shown.lock().unwrap_or_else(PoisonError::into_inner);
    if *shown == Some(count) {
        return;
    }
    let Some(icon) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let result = icon
        .set_title(title(count))
        .and_then(|()| icon.set_tooltip(Some(tooltip(count))));
    match result {
        Ok(()) => *shown = Some(count),
        Err(error) => tracing::warn!(%error, "could not update the menu bar count"),
    }
}

/// Rebuilds the menu for a new connection state. Does nothing before the item exists.
pub fn connection_changed<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    let mut connection = tray
        .connection
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if *connection == Some(state) {
        return;
    }
    let Some(icon) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match build_menu(app, state).and_then(|menu| icon.set_menu(Some(menu))) {
        Ok(()) => *connection = Some(state),
        Err(error) => tracing::warn!(%error, "could not update the menu bar menu"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, status: SessionStatus) -> SessionSummary {
        use nakama_schema::{EventKind, Source, Timestamp};

        SessionSummary {
            key: SessionKey {
                source: Source::ClaudeCode,
                id: id.to_owned(),
            },
            status,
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
            attention: None,
            error: None,
            end_reason: None,
            last_prompt_preview: None,
            last_message_preview: None,
            first_event_at: Timestamp::from_micros(1),
            last_event_at: Timestamp::from_micros(1),
            last_event_kind: EventKind::SessionStarted,
        }
    }

    fn key(id: &str) -> SessionKey {
        session(id, SessionStatus::Idle).key
    }

    fn changed(sessions: Vec<SessionSummary>) -> SessionsChanged {
        SessionsChanged {
            sessions,
            hidden: Vec::new(),
        }
    }

    #[test]
    fn counts_only_sessions_that_need_you() {
        let mut needs_you = NeedsYou::default();
        needs_you.changed(&changed(vec![
            session("a", SessionStatus::NeedsYou),
            session("b", SessionStatus::Idle),
            session("c", SessionStatus::Working),
            session("d", SessionStatus::Ended),
            session("e", SessionStatus::NeedsYou),
        ]));
        assert_eq!(needs_you.count(), 2);
    }

    #[test]
    fn idle_never_counts() {
        let mut needs_you = NeedsYou::default();
        needs_you.seed(&[session("a", SessionStatus::Idle)]);
        assert_eq!(needs_you.count(), 0);
        needs_you.changed(&changed(vec![session("b", SessionStatus::Idle)]));
        assert_eq!(needs_you.count(), 0);
        // A session that was waiting and goes idle stops counting.
        needs_you.changed(&changed(vec![session("c", SessionStatus::NeedsYou)]));
        assert_eq!(needs_you.count(), 1);
        needs_you.changed(&changed(vec![session("c", SessionStatus::Idle)]));
        assert_eq!(needs_you.count(), 0);
    }

    #[test]
    fn hidden_and_deleted_sessions_stop_counting() {
        let mut needs_you = NeedsYou::default();
        needs_you.changed(&changed(vec![
            session("a", SessionStatus::NeedsYou),
            session("b", SessionStatus::NeedsYou),
        ]));
        needs_you.changed(&SessionsChanged {
            sessions: Vec::new(),
            hidden: vec![key("a")],
        });
        assert_eq!(needs_you.count(), 1);
        needs_you.removed(&[key("b")]);
        assert_eq!(needs_you.count(), 0);
    }

    #[test]
    fn a_change_event_wins_over_the_startup_listing() {
        let mut needs_you = NeedsYou::default();
        // The session stopped waiting after the listing was read, and its event came first.
        needs_you.changed(&changed(vec![session("a", SessionStatus::Working)]));
        needs_you.removed(&[key("gone")]);
        needs_you.seed(&[
            session("a", SessionStatus::NeedsYou),
            session("gone", SessionStatus::NeedsYou),
            session("b", SessionStatus::NeedsYou),
        ]);
        assert_eq!(needs_you.count(), 1);
    }

    #[test]
    fn the_title_is_the_count_and_none_at_zero() {
        assert_eq!(title(0), None);
        assert_eq!(title(1).as_deref(), Some("1"));
        assert_eq!(title(COUNT_MAX).as_deref(), Some("99"));
        assert_eq!(title(COUNT_MAX + 1).as_deref(), Some("99+"));
        assert_eq!(tooltip(0), "Nakama");
        assert_eq!(tooltip(1), "Nakama · 1 session needs you");
        assert_eq!(tooltip(3), "Nakama · 3 sessions need you");
    }

    #[test]
    fn the_menu_has_open_the_connection_items_and_quit() {
        use Entry::{Connection, Open, Quit, Separator};
        use ReviewAction::{Connect, Disconnect};

        assert_eq!(
            entries(ConnectionState::NotConnected),
            [Open, Separator, Connection(Connect), Separator, Quit]
        );
        assert_eq!(
            entries(ConnectionState::Connected),
            [Open, Separator, Connection(Disconnect), Separator, Quit]
        );
        assert_eq!(
            entries(ConnectionState::NeedsRepair),
            [
                Open,
                Separator,
                Connection(Connect),
                Connection(Disconnect),
                Separator,
                Quit
            ]
        );
    }
}
