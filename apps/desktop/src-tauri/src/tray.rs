//! The menu bar item (PRD 06 FR-1, FR-4): a template image with the Needs you count beside it.
//!
//! - **Icon.** `icons/tray-template.png`, the app icon's drawing as a one-colour template image
//!   (rendered from `icons/tray-template.svg`), so macOS tints it for light, dark and tinted menu
//!   bars.
//! - **Count.** The item's title, in the menu bar font (SHL-P1): the number of sessions that need
//!   the user, capped at 99+ like the sidebar's badge, and no title at zero. Idle, Working and
//!   Ended never count. It comes from the same summaries the webview gets, so ignored sessions
//!   never count either: [`NeedsYou`] keeps the sessions waiting from the change events, seeded by
//!   one read-only listing at startup.
//! - **Never waits for the main thread.** The count changes on the change task, which the exit
//!   path waits for (`SessionReader::finish`) while it blocks the main thread. So the title is set
//!   in a task queued on the main thread, never awaited, and [`stop`] turns updates off as the app
//!   exits.
//! - **Clicks.** A left click opens the popover (SHL-5, [`crate::popover`]). A right click, or a
//!   Control-click, shows the menu: Open Nakama, the app menu's Connect or Disconnect items (until
//!   INS-7a removes them), and Quit. The menu answers its own items. While a connected Claude Code is not
//!   reporting (Q40, INS-9), a first item says so and opens the window, where Home shows what to
//!   check.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use nakama_schema::SessionKey;
use tauri::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::installer::{ConnectionState, ReviewAction, menu as connection_menu};
use crate::sessions::{SessionReader, SessionStatus, SessionSummary, SessionsChanged};

/// The tray icon's id.
const TRAY_ID: &str = "main";
const OPEN_ID: &str = "tray-open";
const CONNECT_ID: &str = "tray-connect-claude-code";
const DISCONNECT_ID: &str = "tray-disconnect-claude-code";
const QUIT_ID: &str = "tray-quit";
const NOT_REPORTING_ID: &str = "tray-not-reporting";

/// The connection as the menu shows it: its state, and whether its sessions are not reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuConnection {
    pub state: ConnectionState,
    /// A connected Claude Code's sessions send nothing (Q40).
    pub not_reporting: bool,
}

impl MenuConnection {
    #[must_use]
    pub const fn new(state: ConnectionState) -> Self {
        Self {
            state,
            not_reporting: false,
        }
    }
}

/// The largest count shown in full; more shows as `99+`, as the sidebar's badge does.
pub const COUNT_MAX: usize = 99;

/// The sessions that need the user. Holds only those, once the startup listing is in; before it,
/// also the sessions a change event reported not waiting (`false`), so the listing, which may be
/// older, does not count them.
#[derive(Debug, Default)]
pub struct NeedsYou {
    sessions: HashMap<SessionKey, bool>,
    seeded: bool,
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

    fn set(&mut self, key: &SessionKey, needs_you: bool) {
        if needs_you || !self.seeded {
            self.sessions.insert(key.clone(), needs_you);
        } else {
            self.sessions.remove(key);
        }
    }

    /// Takes the newest summaries from a change event, and drops the sessions it hides.
    pub fn changed(&mut self, changed: &SessionsChanged) {
        for session in &changed.sessions {
            self.set(&session.key, needs_you(session));
        }
        for key in &changed.hidden {
            self.set(key, false);
        }
    }

    /// Drops sessions retention deleted.
    pub fn removed(&mut self, keys: &[SessionKey]) {
        for key in keys {
            self.set(key, false);
        }
    }

    /// Takes the startup listing. A session a change event already reported keeps that state: the
    /// listing may have been read before that change, and every later change sends an event.
    /// Afterwards only waiting sessions are kept.
    pub fn seed(&mut self, sessions: &[SessionSummary]) {
        for session in sessions {
            self.sessions
                .entry(session.key.clone())
                .or_insert_with(|| needs_you(session));
        }
        self.sessions.retain(|_, &mut needs| needs);
        self.seeded = true;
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
    /// "Claude Code may not be reporting": opens the window, where Home says what to check.
    NotReporting,
    /// Opens the window.
    Open,
    /// The app menu's Connect or Disconnect item.
    Connection(ReviewAction),
    /// A line between groups.
    Separator,
    /// Quits Nakama.
    Quit,
}

/// The menu for a `connection`: a line when it is not reporting, Open Nakama, the Connect or
/// Disconnect items the app menu shows, and Quit.
#[must_use]
pub fn entries(connection: MenuConnection) -> Vec<Entry> {
    let mut entries = Vec::new();
    if connection.not_reporting {
        entries.extend([Entry::NotReporting, Entry::Separator]);
    }
    entries.extend([Entry::Open, Entry::Separator]);
    entries.extend(
        connection_menu::items_for(connection.state)
            .iter()
            .map(|&action| Entry::Connection(action)),
    );
    entries.extend([Entry::Separator, Entry::Quit]);
    entries
}

/// The menu item id of `entry`; `None` for a separator.
#[must_use]
pub fn id_for(entry: Entry) -> Option<&'static str> {
    match entry {
        Entry::NotReporting => Some(NOT_REPORTING_ID),
        Entry::Open => Some(OPEN_ID),
        Entry::Connection(ReviewAction::Connect) => Some(CONNECT_ID),
        Entry::Connection(ReviewAction::Disconnect) => Some(DISCONNECT_ID),
        Entry::Separator => None,
        Entry::Quit => Some(QUIT_ID),
    }
}

/// The menu entry a clicked item `id` stands for; `None` for another menu's item.
#[must_use]
pub fn entry_for(id: &str) -> Option<Entry> {
    match id {
        NOT_REPORTING_ID => Some(Entry::NotReporting),
        OPEN_ID => Some(Entry::Open),
        CONNECT_ID => Some(Entry::Connection(ReviewAction::Connect)),
        DISCONNECT_ID => Some(Entry::Connection(ReviewAction::Disconnect)),
        QUIT_ID => Some(Entry::Quit),
        _ => None,
    }
}

fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    connection: MenuConnection,
) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for entry in entries(connection) {
        let text = match entry {
            Entry::NotReporting => "Claude Code may not be reporting…",
            Entry::Open => "Open Nakama",
            Entry::Connection(action) => connection_menu::text_for(action, connection.state),
            Entry::Quit => "Quit Nakama",
            Entry::Separator => "",
        };
        let item: Box<dyn IsMenuItem<R>> = match id_for(entry) {
            Some(id) => Box::new(MenuItem::with_id(app, id, text, true, None::<&str>)?),
            None => Box::new(PredefinedMenuItem::separator(app)?),
        };
        menu.append(item.as_ref())?;
    }
    Ok(menu)
}

/// The menu bar item's state, kept in Tauri's state.
#[derive(Debug, Default)]
struct Tray {
    needs_you: Mutex<NeedsYou>,
    /// The count last sent to the item, so an unchanged count is not sent again.
    shown: Mutex<Option<usize>>,
    /// The connection the menu was last built for.
    connection: Mutex<Option<MenuConnection>>,
    /// Set as the app exits: nothing is sent to the item any more.
    stopped: AtomicBool,
}

impl Tray {
    /// Applies `change`, and returns the count to show when it differs from the one last sent.
    fn next_count(&self, change: impl FnOnce(&mut NeedsYou)) -> Option<usize> {
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        let count = {
            let mut needs_you = self
                .needs_you
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            change(&mut needs_you);
            needs_you.count()
        };
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        (*shown != Some(count)).then(|| {
            *shown = Some(count);
            count
        })
    }

    /// Applies `change` to the connection the menu shows, and returns the new one when the menu
    /// needs rebuilding for it; records it as built.
    fn next_connection(&self, change: impl FnOnce(&mut MenuConnection)) -> Option<MenuConnection> {
        if self.stopped.load(Ordering::Acquire) {
            return None;
        }
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut next = connection.unwrap_or(MenuConnection::new(ConnectionState::NotConnected));
        change(&mut next);
        (*connection != Some(next)).then(|| {
            *connection = Some(next);
            next
        })
    }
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
        .menu(&build_menu(app, MenuConnection::new(state))?)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_icon_event)
        .build(app)?;
    *tray.shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(0);
    *tray
        .connection
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(MenuConnection::new(state));
    app.manage(tray);
    Ok(())
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands tray handlers an owned event"
)]
fn on_tray_icon_event<R: Runtime>(tray: &TrayIcon<R>, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button,
        button_state,
        rect,
        ..
    } = event
    {
        crate::popover::clicked(tray.app_handle(), button, button_state, rect);
    }
}

/// Shows the item's menu, as a right click does (for a Control-click). Queued on the main thread,
/// never awaited: the menu runs its own loop until it closes.
pub fn show_menu<R: Runtime>(app: &AppHandle<R>) {
    let Some(icon) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "tray-icon is Tauri's dependency, not this crate's, so its method cannot be named"
    )]
    let queued = app.run_on_main_thread(move || {
        if let Err(error) = icon.with_inner_tray_icon(|inner| inner.show_menu()) {
            tracing::warn!(%error, "could not show the menu bar menu");
        }
    });
    if let Err(error) = queued {
        tracing::warn!(%error, "could not queue the menu bar menu");
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands menu handlers an owned event"
)]
fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match entry_for(event.id().as_ref()) {
        Some(Entry::Open | Entry::NotReporting) => crate::window::open(app),
        Some(Entry::Connection(action)) => connection_menu::pick(app, action),
        // Through `ExitRequested` and `Exit`, which flush state.
        Some(Entry::Quit) => app.exit(0),
        Some(Entry::Separator) | None => {}
    }
}

/// Whether [`stop`] has run.
#[cfg(test)]
#[must_use]
pub fn is_stopped<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Tray>()
        .is_some_and(|tray| tray.stopped.load(Ordering::Acquire))
}

/// Keeps the item's state without a tray icon, which the mock runtime cannot make.
#[cfg(test)]
pub fn manage_for_test<R: Runtime>(app: &AppHandle<R>) {
    app.manage(Tray::default());
}

/// Stops updating the item: the app is exiting. Call it first thing in `RunEvent::Exit`.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.stopped.store(true, Ordering::Release);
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
        match reader.visible_summaries().await {
            Ok(sessions) => update(&app, |needs_you| needs_you.seed(&sessions)),
            Err(error) => tracing::warn!(?error, "could not list sessions for the menu bar count"),
        }
    });
}

fn update<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut NeedsYou)) {
    let Some(count) = app
        .try_state::<Tray>()
        .and_then(|tray| tray.next_count(change))
    else {
        return;
    };
    let Some(icon) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    // Queued, never awaited: see the module documentation.
    let queued = app.run_on_main_thread(move || {
        let result = icon
            .set_title(title(count))
            .and_then(|()| icon.set_tooltip(Some(tooltip(count))));
        if let Err(error) = result {
            tracing::warn!(%error, "could not update the menu bar count");
        }
    });
    if let Err(error) = queued {
        tracing::warn!(%error, "could not queue the menu bar count");
    }
}

/// Rebuilds the menu for a new connection state. Does nothing before the item exists, or once the
/// app is exiting. Queued on the main thread, never awaited.
pub fn connection_changed<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) {
    rebuild(app, |connection| connection.state = state);
}

/// Rebuilds the menu when whether Claude Code's sessions report changed (Q40, INS-9), as
/// [`connection_changed`] does.
pub fn reporting_changed<R: Runtime>(app: &AppHandle<R>, not_reporting: bool) {
    rebuild(app, |connection| connection.not_reporting = not_reporting);
}

fn rebuild<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut MenuConnection)) {
    let next = app
        .try_state::<Tray>()
        .and_then(|tray| tray.next_connection(change));
    let (Some(connection), Some(icon)) = (next, app.tray_by_id(TRAY_ID)) else {
        return;
    };
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        if let Err(error) =
            build_menu(&handle, connection).and_then(|menu| icon.set_menu(Some(menu)))
        {
            tracing::warn!(%error, "could not update the menu bar menu");
        }
    });
    if let Err(error) = queued {
        tracing::warn!(%error, "could not queue the menu bar menu");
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
            attentions: Vec::new(),
            plan: None,
            plan_at: None,
            permission_mode: None,
            effort: None,
            process: None,
            transcript_path: None,
            subagents: Vec::new(),
            error: None,
            end_reason: None,
            last_prompt_preview: None,
            last_message_preview: None,
            last_message_at: None,
            unread: false,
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

    /// Unread (PRD 03 FR-18b) never drives the badge, which stays Needs you only.
    #[test]
    fn unread_never_counts() {
        let unread = |id: &str| SessionSummary {
            unread: true,
            last_message_at: Some(nakama_schema::Timestamp::from_micros(1)),
            ..session(id, SessionStatus::Idle)
        };
        let mut needs_you = NeedsYou::default();
        needs_you.seed(&[unread("a")]);
        needs_you.changed(&changed(vec![
            unread("b"),
            session("c", SessionStatus::NeedsYou),
        ]));
        assert_eq!(needs_you.count(), 1);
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
    fn once_listed_only_waiting_sessions_are_kept() {
        let mut needs_you = NeedsYou::default();
        needs_you.changed(&changed(vec![session("a", SessionStatus::Idle)]));
        needs_you.seed(&[
            session("b", SessionStatus::NeedsYou),
            session("c", SessionStatus::Ended),
        ]);
        assert_eq!(needs_you.sessions.len(), 1);
        // A thousand sessions that come and go leave nothing behind.
        for n in 0..1000 {
            let id = format!("s{n}");
            needs_you.changed(&changed(vec![session(&id, SessionStatus::NeedsYou)]));
            needs_you.changed(&changed(vec![session(&id, SessionStatus::Idle)]));
        }
        needs_you.removed(&[key("b")]);
        assert_eq!(needs_you.count(), 0);
        assert!(needs_you.sessions.is_empty());
    }

    #[test]
    fn an_unchanged_count_is_not_sent_again() {
        let tray = Tray::default();
        let wait = |id: &'static str| {
            move |needs_you: &mut NeedsYou| {
                needs_you.changed(&changed(vec![session(id, SessionStatus::NeedsYou)]));
            }
        };

        assert_eq!(tray.next_count(wait("a")), Some(1));
        // The same session again, or one that does not count: nothing to send.
        assert_eq!(tray.next_count(wait("a")), None);
        assert_eq!(
            tray.next_count(
                |needs_you| needs_you.changed(&changed(vec![session("b", SessionStatus::Idle)]))
            ),
            None
        );
        assert_eq!(tray.next_count(wait("b")), Some(2));
    }

    #[test]
    fn nothing_is_sent_once_the_app_exits() {
        let tray = Tray::default();
        let set = |state| move |c: &mut MenuConnection| c.state = state;
        assert!(
            tray.next_connection(set(ConnectionState::Connected))
                .is_some()
        );
        assert!(
            tray.next_connection(set(ConnectionState::Connected))
                .is_none()
        );
        // Not reporting rebuilds the menu once, keeping the state.
        assert_eq!(
            tray.next_connection(|c| c.not_reporting = true),
            Some(MenuConnection {
                state: ConnectionState::Connected,
                not_reporting: true,
            })
        );
        assert!(tray.next_connection(|c| c.not_reporting = true).is_none());
        tray.stopped.store(true, Ordering::Release);

        assert_eq!(
            tray.next_count(|needs_you| needs_you
                .changed(&changed(vec![session("a", SessionStatus::NeedsYou)]))),
            None
        );
        assert!(
            tray.next_connection(set(ConnectionState::NotConnected))
                .is_none()
        );
    }

    #[test]
    fn each_menu_item_id_reads_back_as_its_entry() {
        let mut seen: Vec<(&str, Entry)> = Vec::new();
        for state in [
            ConnectionState::NotConnected,
            ConnectionState::Connected,
            ConnectionState::NeedsRepair,
            ConnectionState::Error,
        ] {
            for entry in entries(MenuConnection {
                state,
                not_reporting: true,
            }) {
                let Some(id) = id_for(entry) else {
                    assert_eq!(entry, Entry::Separator);
                    continue;
                };
                assert_eq!(entry_for(id), Some(entry), "{id}");
                // One id per entry.
                match seen.iter().find(|(seen_id, _)| *seen_id == id) {
                    Some(&(_, seen_entry)) => assert_eq!(seen_entry, entry, "{id}"),
                    None => seen.push((id, entry)),
                }
            }
        }
        assert_eq!(seen.len(), 5);
        // Another menu's items are not this menu's.
        assert_eq!(entry_for("connect-claude-code"), None);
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

        let menu = |state| entries(MenuConnection::new(state));
        assert_eq!(
            menu(ConnectionState::NotConnected),
            [Open, Separator, Connection(Connect), Separator, Quit]
        );
        assert_eq!(
            menu(ConnectionState::Connected),
            [Open, Separator, Connection(Disconnect), Separator, Quit]
        );
        assert_eq!(
            entries(MenuConnection {
                state: ConnectionState::Connected,
                not_reporting: true,
            }),
            [
                Entry::NotReporting,
                Separator,
                Open,
                Separator,
                Connection(Disconnect),
                Separator,
                Quit
            ]
        );
        assert_eq!(
            menu(ConnectionState::NeedsRepair),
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
