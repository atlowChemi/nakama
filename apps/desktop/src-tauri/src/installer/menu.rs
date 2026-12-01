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
//!
//! The menu bar item's menu (SHL-3, `crate::tray`) shows the same items under its own ids and
//! answers them with [`pick`]; they go with this module.

use std::sync::{Mutex, PoisonError};

use tauri::menu::{Menu, MenuEvent, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use super::{ConnectionMenuPicked, ConnectionState, ReviewAction};

const CONNECT_ID: &str = "connect-claude-code";
const DISCONNECT_ID: &str = "disconnect-claude-code";

/// The app menu's item id for `action`.
#[must_use]
pub fn id_for(action: ReviewAction) -> &'static str {
    match action {
        ReviewAction::Connect => CONNECT_ID,
        ReviewAction::Disconnect => DISCONNECT_ID,
    }
}

/// The action a clicked app menu item `id` stands for; `None` for another item.
#[must_use]
pub fn action_for(id: &str) -> Option<ReviewAction> {
    match id {
        CONNECT_ID => Some(ReviewAction::Connect),
        DISCONNECT_ID => Some(ReviewAction::Disconnect),
        _ => None,
    }
}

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

/// The text of `action`'s item for `state`.
#[must_use]
pub fn text_for(action: ReviewAction, state: ConnectionState) -> &'static str {
    match action {
        ReviewAction::Connect => connect_text(state),
        ReviewAction::Disconnect => DISCONNECT_TEXT,
    }
}

const DISCONNECT_TEXT: &str = "Disconnect Claude Code…";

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
    let connect = MenuItem::with_id(
        app,
        id_for(ReviewAction::Connect),
        "Connect Claude Code…",
        true,
        None::<&str>,
    )?;
    let disconnect = MenuItem::with_id(
        app,
        id_for(ReviewAction::Disconnect),
        DISCONNECT_TEXT,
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

/// Shows the item for `state`, in the app menu and the menu bar item's menu. Does nothing for a
/// menu that was never installed.
pub fn update<R: Runtime>(app: &AppHandle<R>, state: ConnectionState) {
    crate::tray::connection_changed(app, state);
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
    if let Some(action) = action_for(event.id().as_ref()) {
        pick(app, action);
    }
}

/// Answers a Connect or Disconnect item, from either menu: opens the window and tells the webview.
pub fn pick<R: Runtime>(app: &AppHandle<R>, action: ReviewAction) {
    crate::window::open(app);
    if let Err(error) = (ConnectionMenuPicked { action }).emit(app) {
        tracing::warn!(%error, "could not send connection_menu_picked to the webview");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_item_id_reads_back_as_its_action() {
        for action in [ReviewAction::Connect, ReviewAction::Disconnect] {
            assert_eq!(action_for(id_for(action)), Some(action));
        }
        assert_ne!(
            id_for(ReviewAction::Connect),
            id_for(ReviewAction::Disconnect)
        );
        assert_eq!(action_for("tray-open"), None);
        assert_eq!(
            text_for(ReviewAction::Disconnect, ConnectionState::Connected),
            "Disconnect Claude Code…"
        );
        assert_eq!(
            text_for(ReviewAction::Connect, ConnectionState::NeedsRepair),
            "Review Claude Code Connection…"
        );
    }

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
