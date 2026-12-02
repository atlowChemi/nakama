//! Opening the main window on a screen from outside it (PRD 06 FR-11): the popover opens a
//! session's conversation or Connect.
//!
//! The window opens at once; where it goes is kept until its page takes it
//! ([`take_destination`]). [`DestinationRequested`] tells a running page to take it, and a page
//! that loads later takes it as it starts, so neither a page still loading nor one that never
//! heard the event loses it. Each one is handed out once.

use std::sync::{Mutex, PoisonError};

use nakama_schema::SessionKey;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

/// Where to open the main window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Destination {
    /// A session's conversation.
    Session { session: SessionKey },
    /// The Connect review.
    Connect,
}

/// The destination waiting for the page, kept in Tauri's state.
#[derive(Debug, Default)]
pub struct Pending(Mutex<Option<Destination>>);

impl Pending {
    /// Keeps `destination`, replacing one the page has not taken yet: the newest wins.
    pub fn set(&self, destination: Destination) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(destination);
    }

    /// Hands the destination out, once.
    pub fn take(&self) -> Option<Destination> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// A destination is waiting: the page takes it with [`take_destination`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct DestinationRequested;

/// Opens the main window, on `destination` when one is given.
pub fn open<R: Runtime>(app: &AppHandle<R>, destination: Option<Destination>) {
    if let Some(destination) = destination {
        if let Some(pending) = app.try_state::<Pending>() {
            pending.set(destination);
        } else {
            tracing::warn!("no place to keep the destination: it is not opened");
        }
    }
    crate::window::open(app);
    if let Err(error) = DestinationRequested.emit_to(app, crate::window::MAIN) {
        tracing::warn!(%error, "could not send destination_requested to the window");
    }
}

/// The destination waiting for the window's page, once; `None` when there is none.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn take_destination(pending: State<'_, Pending>) -> Option<Destination> {
    pending.take()
}

#[cfg(test)]
mod tests {
    use nakama_schema::Source;

    use super::*;

    fn session(id: &str) -> Destination {
        Destination::Session {
            session: SessionKey {
                source: Source::ClaudeCode,
                id: id.to_owned(),
            },
        }
    }

    #[test]
    fn a_destination_is_handed_out_once_and_the_newest_wins() {
        let pending = Pending::default();
        assert_eq!(pending.take(), None);
        pending.set(session("a"));
        pending.set(Destination::Connect);
        assert_eq!(pending.take(), Some(Destination::Connect));
        assert_eq!(pending.take(), None);
    }

    #[test]
    fn opening_keeps_the_destination_for_the_page() {
        let app = tauri::test::mock_app();
        app.manage(Pending::default());
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![DestinationRequested])
            .mount_events(app.handle());
        // The mock app has no main window: opening only keeps the destination and tells the page.
        open(app.handle(), Some(session("a")));
        assert_eq!(app.state::<Pending>().take(), Some(session("a")));
        open(app.handle(), None);
        assert_eq!(app.state::<Pending>().take(), None);
    }

    #[test]
    fn destinations_reach_the_page_tagged_by_kind() {
        assert_eq!(
            serde_json::to_value(session("a")).unwrap(),
            serde_json::json!({
                "kind": "session",
                "session": { "source": "claude-code", "id": "a" }
            })
        );
        assert_eq!(
            serde_json::to_value(Destination::Connect).unwrap(),
            serde_json::json!({ "kind": "connect" })
        );
    }
}
