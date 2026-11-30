//! The app menu's Connect and Disconnect items: the temporary way to reach them until Settings'
//! Integrations section (INS-7a) exists. The sidebar (SHL-2) offers Connect only, so Disconnect is
//! reached from here alone. Remove this module with INS-7a.
//!
//! The app menu (the one named Nakama) holds "Connect Claude Code…" while Claude Code is not
//! connected and "Disconnect Claude Code…" while it is. While the connection needs attention (a
//! repair the launch check could not make), it holds both, the first as "Review Claude Code
//! Connection…": a Connect review shows the fix. Picking one sends
//! [`ConnectionMenuPicked`] to the webview, which opens the review (Connect) or the confirmation
//! (Disconnect); nothing is written from the menu itself.

use std::sync::{Mutex, PoisonError};

use tauri::menu::{Menu, MenuEvent, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use super::{ConnectionMenuPicked, ConnectionState, ReviewAction};

const CONNECT_ID: &str = "connect-claude-code";
const DISCONNECT_ID: &str = "disconnect-claude-code";

/// Where the item goes in the app menu: after "About Nakama" and its separator.
const POSITION: usize = 2;

/// The menu items to show for `state`, in order: Disconnect once anything is installed, Connect
/// otherwise, and both while the connection needs attention.
#[must_use]
pub fn items_for(state: ConnectionState) -> &'static [ReviewAction] {
    match state {
        ConnectionState::Connected => &[ReviewAction::Disconnect],
        ConnectionState::NeedsRepair => &[ReviewAction::Connect, ReviewAction::Disconnect],
        ConnectionState::NotConnected | ConnectionState::Error => &[ReviewAction::Connect],
    }
}

/// The Connect item's text for `state`.
#[must_use]
pub fn connect_text(state: ConnectionState) -> &'static str {
    if state == ConnectionState::NeedsRepair {
        "Review Claude Code Connection…"
    } else {
        "Connect Claude Code…"
    }
}

/// The app menu and the two items, kept in Tauri's state to swap them.
struct ConnectionMenu<R: Runtime> {
    app_menu: Submenu<R>,
    connect: MenuItem<R>,
    disconnect: MenuItem<R>,
    shown: Mutex<Vec<ReviewAction>>,
}

impl<R: Runtime> ConnectionMenu<R> {
    fn item(&self, action: ReviewAction) -> &MenuItem<R> {
        match action {
            ReviewAction::Connect => &self.connect,
            ReviewAction::Disconnect => &self.disconnect,
        }
    }

    fn show(&self, state: ConnectionState) -> tauri::Result<()> {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        self.connect.set_text(connect_text(state))?;
        let items = items_for(state);
        if shown.as_slice() == items {
            return Ok(());
        }
        for old in shown.drain(..) {
            self.app_menu.remove(self.item(old))?;
        }
        for (i, &action) in items.iter().enumerate() {
            self.app_menu.insert(self.item(action), POSITION + i)?;
            shown.push(action);
        }
        Ok(())
    }
}

/// Sets the app's menu: the default one, with the item for `state` in the app menu.
///
/// # Errors
///
/// A menu error from Tauri.
pub fn install<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) -> tauri::Result<()> {
    let menu = Menu::default(app)?;
    let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() else {
        return Ok(());
    };
    let connect = MenuItem::with_id(app, CONNECT_ID, "Connect Claude Code…", true, None::<&str>)?;
    let disconnect = MenuItem::with_id(
        app,
        DISCONNECT_ID,
        "Disconnect Claude Code…",
        true,
        None::<&str>,
    )?;
    app_menu.insert(&PredefinedMenuItem::separator(app)?, POSITION)?;
    let connection_menu = ConnectionMenu {
        app_menu,
        connect,
        disconnect,
        shown: Mutex::new(Vec::new()),
    };
    connection_menu.show(state)?;
    app.set_menu(menu)?;
    app.manage(connection_menu);
    app.on_menu_event(on_menu_event);
    Ok(())
}

/// Shows the item for `state`. Does nothing if the menu was never installed.
pub fn update<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) {
    if let Some(menu) = app.try_state::<ConnectionMenu<R>>()
        && let Err(error) = menu.show(state)
    {
        tracing::warn!(%error, "could not update the app menu");
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands menu handlers an owned event"
)]
fn on_menu_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let action = match event.id().as_ref() {
        CONNECT_ID => ReviewAction::Connect,
        DISCONNECT_ID => ReviewAction::Disconnect,
        _ => return,
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Err(error) = (ConnectionMenuPicked { action }).emit(app) {
        tracing::warn!(%error, "could not send connection_menu_picked to the webview");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_connect_until_something_is_installed_and_both_when_it_needs_attention() {
        use ReviewAction::{Connect, Disconnect};

        assert_eq!(items_for(ConnectionState::NotConnected), [Connect]);
        assert_eq!(items_for(ConnectionState::Error), [Connect]);
        assert_eq!(items_for(ConnectionState::Connected), [Disconnect]);
        assert_eq!(
            items_for(ConnectionState::NeedsRepair),
            [Connect, Disconnect]
        );
        assert_eq!(
            connect_text(ConnectionState::NeedsRepair),
            "Review Claude Code Connection…"
        );
        assert_eq!(
            connect_text(ConnectionState::NotConnected),
            "Connect Claude Code…"
        );
    }
}
