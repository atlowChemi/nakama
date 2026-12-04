//! The main window and the Dock icon (PRD 06 FR-1, FR-2), as SHL-P1 found them to work.
//!
//! - **Close hides.** Closing the window hides it; Nakama keeps running in the menu bar. A full
//!   screen window leaves full screen first and hides once the animation ends: hidden while full
//!   screen, it would leave its empty Space behind.
//! - **The Dock icon follows the window** (Q27's proposal, which follows the design's Icon board):
//!   the app is a regular app, with a Dock icon and a place in ⌘Tab, while the window is shown,
//!   and an accessory app, with neither, while it is hidden. It switches with
//!   `set_activation_policy`; `set_dock_visibility` drops a hide that comes within 1 s of a show.
//! - **No Dock icon at launch.** `LSUIElement` in `Info.plist` starts the app as an accessory app,
//!   and `lib.rs` sets the accessory policy on the built `App` before `run()`; set in `setup()`,
//!   the Dock icon would flash. A dev build has no `Info.plist`, so it starts with one.
//! - **Opening is idempotent.** A Dock click, launching Nakama again, and a notification click
//!   (SHL-4) all send `Reopen`, and a notification click opens the window itself too.
//! - **Quit.** ⌘Q, the Dock's Quit and logout quit at once (Q41's proposal: as any Mac app);
//!   `RunEvent::Exit` flushes state.
//! - **The window at launch** (Q42's proposal): a login launch shows only the menu bar item; any
//!   other launch opens the window. A login launch is told apart by its Apple event (`oapp` with
//!   `prdt` `lgit`); see [`Launch`].

use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};
use tauri_specta::Event;

/// The main window's label, in `tauri.conf.json`.
pub const MAIN: &str = "main";

/// Whether the app has a Dock icon: [`tauri::ActivationPolicy`] without the macOS-only type, so the
/// rules test on any platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dock {
    /// A regular app: a Dock icon, a place in ⌘Tab, its menus in the menu bar.
    Shown,
    /// An accessory app: only the menu bar item.
    Hidden,
}

/// Nakama showed or hid the main window, sent to its page: closing the window hides it (PRD 06
/// FR-1). The page stops reading what it only shows while the window is hidden, and not when the
/// webview only says it is out of sight (another window over it, another Space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct MainWindowShown {
    /// Shown (`true`) or hidden.
    pub shown: bool,
}

/// One step of opening or hiding the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Switch the activation policy.
    Dock(Dock),
    /// Show the window, unminimized.
    Show,
    /// Bring the app and the window to the front.
    Focus,
    /// Hide the window.
    Hide,
}

/// Opening: the Dock icon first, so the app's menus are in the menu bar as soon as it is in front
/// (SHL-P1, M1), then the window.
pub const OPEN: [Step; 3] = [Step::Dock(Dock::Shown), Step::Show, Step::Focus];

/// Hiding: the window first, then the Dock icon.
pub const HIDE: [Step; 2] = [Step::Hide, Step::Dock(Dock::Hidden)];

/// The Apple event that launched the app (see [`crate::macos::launch_event`]): its event id and
/// the `prdt` parameter, both four-character codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchEvent {
    /// The event id: `oapp` for a launch.
    pub id: u32,
    /// Why macOS opened the app, when it says.
    pub reason: Option<u32>,
}

/// How this process was launched, as far as the launch Apple event tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// macOS opened Nakama as a login item.
    Login,
    /// Opened for another reason: Finder, Spotlight, `open`, a notification, or a shell running
    /// the executable (`pnpm tauri dev`), which `AppKit` also sends an `oapp`.
    Opened,
    /// No launch event at all.
    Direct,
}

const fn code(bytes: [u8; 4]) -> u32 {
    u32::from_be_bytes(bytes)
}

impl Launch {
    /// Reads the launch event.
    #[must_use]
    pub fn from_event(event: Option<LaunchEvent>) -> Self {
        match event {
            None => Self::Direct,
            Some(LaunchEvent { id, reason })
                if id == code(*b"oapp") && reason == Some(code(*b"lgit")) =>
            {
                Self::Login
            }
            Some(_) => Self::Opened,
        }
    }

    /// Whether the window opens at launch: always, except at a login launch (Q42).
    #[must_use]
    pub fn shows_window(self) -> bool {
        self != Self::Login
    }
}

/// A four-character code as text, for the log.
#[must_use]
pub fn four_cc(code: u32) -> String {
    code.to_be_bytes()
        .iter()
        .map(|&byte| {
            if byte.is_ascii_graphic() || byte == b' ' {
                char::from(byte)
            } else {
                '?'
            }
        })
        .collect()
}

fn run<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, steps: &[Step]) {
    for &step in steps {
        let result = match step {
            Step::Dock(dock) => set_dock(app, dock),
            Step::Show => window.show(),
            Step::Focus => window.set_focus(),
            Step::Hide => window.hide(),
        };
        if let Err(error) = result {
            tracing::warn!(%error, ?step, "could not change the main window");
            continue;
        }
        // Shown, even if it stays minimized: its page is told so either way.
        if step == Step::Show
            && let Err(error) = window.unminimize()
        {
            tracing::warn!(%error, "could not unminimize the main window");
        }
        let shown = match step {
            Step::Show => true,
            Step::Hide => false,
            Step::Dock(_) | Step::Focus => continue,
        };
        if let Err(error) = (MainWindowShown { shown }).emit_to(app, MAIN) {
            tracing::warn!(%error, shown, "could not tell the main window it was shown or hidden");
        }
    }
}

#[cfg(target_os = "macos")]
fn set_dock<R: Runtime>(app: &AppHandle<R>, dock: Dock) -> tauri::Result<()> {
    app.set_activation_policy(match dock {
        Dock::Shown => tauri::ActivationPolicy::Regular,
        Dock::Hidden => tauri::ActivationPolicy::Accessory,
    })
}

#[cfg(not(target_os = "macos"))]
#[expect(clippy::unnecessary_wraps, reason = "matches the macOS version")]
fn set_dock<R: Runtime>(_app: &AppHandle<R>, _dock: Dock) -> tauri::Result<()> {
    Ok(())
}

/// Opens the main window in front, with the Dock icon. Safe to call when it is already open.
pub fn open<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        run(app, &window, &OPEN);
    }
}

/// Hides the main window and the Dock icon; Nakama keeps running in the menu bar.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        run(app, &window, &HIDE);
    }
}

/// What closing a window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// Let it close: not the main window.
    Allow,
    /// Hide it instead.
    Hide,
    /// Leave full screen, then hide it once the animation has ended.
    LeaveFullScreenThenHide,
}

/// What closing the window `label` does, full screen or not.
#[must_use]
pub fn on_close(label: &str, full_screen: bool) -> Close {
    match (label == MAIN, full_screen) {
        (false, _) => Close::Allow,
        (true, false) => Close::Hide,
        (true, true) => Close::LeaveFullScreenThenHide,
    }
}

/// How long to wait for the end of a full screen exit before hiding the window anyway. The
/// animation takes under a second.
pub const FULL_SCREEN_EXIT_WAIT: Duration = Duration::from_secs(3);

/// Hides the main window instead of closing it: Nakama keeps running in the menu bar (PRD 06
/// FR-1), and tells notifications whether it has focus. Tauri's window event handler.
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &tauri::WindowEvent) {
    // The popover's own rules: hide on blur, and closing hides it.
    if crate::popover::on_window_event(window, event) {
        return;
    }
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            close_requested(window, || api.prevent_close());
        }
        // Notifications stay quiet while the window has focus (SHL-4).
        tauri::WindowEvent::Focused(focused) if window.label() == MAIN => {
            crate::notify::focus_changed(window.app_handle(), *focused);
        }
        _ => {}
    }
}

/// A window being closed, as [`close_requested`] needs it: the Tauri window, a fake in tests.
trait Closing {
    fn label(&self) -> &str;
    fn is_full_screen(&self) -> bool;
    fn hide(&self);
    fn leave_full_screen_then_hide(&self);
}

impl<R: Runtime> Closing for tauri::Window<R> {
    fn label(&self) -> &str {
        tauri::Window::label(self)
    }

    fn is_full_screen(&self) -> bool {
        self.is_fullscreen().unwrap_or(false)
    }

    fn hide(&self) {
        hide(self.app_handle());
    }

    fn leave_full_screen_then_hide(&self) {
        leave_full_screen_then_hide(self);
    }
}

/// Answers a close request: `prevent` keeps the window, which then hides.
fn close_requested(window: &impl Closing, prevent: impl FnOnce()) {
    match on_close(window.label(), window.is_full_screen()) {
        Close::Allow => {}
        Close::Hide => {
            prevent();
            window.hide();
        }
        Close::LeaveFullScreenThenHide => {
            prevent();
            window.leave_full_screen_then_hide();
        }
    }
}

/// Takes the window out of full screen and hides it when macOS reports the exit has ended, or
/// after [`FULL_SCREEN_EXIT_WAIT`] if it never does.
fn leave_full_screen_then_hide<R: Runtime>(window: &tauri::Window<R>) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    // Hides once: on whichever of the notification and the wait comes first.
    let hide_once = {
        let hidden = Arc::new(AtomicBool::new(false));
        let app = window.app_handle().clone();
        move || {
            if !hidden.swap(true, Ordering::AcqRel) {
                hide(&app);
            }
        }
    };
    #[cfg(target_os = "macos")]
    let watched = match (objc2::MainThreadMarker::new(), window.ns_window()) {
        (Some(main_thread), Ok(ns_window)) => {
            crate::macos::after_leaving_full_screen(main_thread, ns_window, hide_once.clone());
            true
        }
        _ => false,
    };
    #[cfg(not(target_os = "macos"))]
    let watched = false;
    if !watched {
        hide_once();
        return;
    }
    if let Err(error) = window.set_fullscreen(false) {
        tracing::warn!(%error, "could not leave full screen; hiding the window as it is");
        hide_once();
        return;
    }
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FULL_SCREEN_EXIT_WAIT).await;
        // Does nothing when the notification already hid it.
        if let Err(error) = app.run_on_main_thread(hide_once) {
            tracing::warn!(%error, "could not hide the window");
        }
    });
}

/// Opens the window at launch unless this is a login launch (Q42). The window is created hidden
/// (`tauri.conf.json`), so a login launch never shows it.
pub fn at_launch<R: Runtime>(app: &AppHandle<R>) {
    // `setup()` runs on the main thread, the one that handles Apple events.
    #[cfg(target_os = "macos")]
    let event = objc2::MainThreadMarker::new().and_then(crate::macos::launch_event);
    #[cfg(not(target_os = "macos"))]
    let event = None;
    let launch = Launch::from_event(event);
    let shows = launch.shows_window();
    let event_text = event.map_or_else(
        || "none".to_owned(),
        |event| {
            format!(
                "{} prdt {}",
                four_cc(event.id),
                event.reason.map_or_else(|| "-".to_owned(), four_cc)
            )
        },
    );
    tracing::info!(event = %event_text, ?launch, shows, "launched");
    #[cfg(debug_assertions)]
    record_launch(&event_text, launch, shows);
    if shows {
        open(app);
    }
}

/// Debug builds only: appends the launch to `$TMPDIR/nakama-launch.log`, so a login launch
/// (whose stderr goes nowhere) can be checked by hand after logging in (Q42). Remove once Q42 is
/// settled.
#[cfg(debug_assertions)]
fn record_launch(event: &str, launch: Launch, shows: bool) {
    use std::io::Write;

    let path = std::env::temp_dir().join("nakama-launch.log");
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let line = format!(
        "{seconds} pid {} event {event} launch {launch:?} window {}\n",
        std::process::id(),
        if shows { "opened" } else { "hidden" }
    );
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        tracing::warn!(%error, path = %path.display(), "could not record the launch");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_main_window_hides_it_and_leaves_full_screen_first() {
        assert_eq!(on_close(MAIN, false), Close::Hide);
        assert_eq!(on_close(MAIN, true), Close::LeaveFullScreenThenHide);
        assert_eq!(on_close("other", false), Close::Allow);
        assert_eq!(on_close("other", true), Close::Allow);
    }

    struct FakeWindow {
        label: &'static str,
        full_screen: bool,
        calls: std::cell::RefCell<Vec<&'static str>>,
    }

    impl Closing for FakeWindow {
        fn label(&self) -> &str {
            self.label
        }
        fn is_full_screen(&self) -> bool {
            self.full_screen
        }
        fn hide(&self) {
            self.calls.borrow_mut().push("hide");
        }
        fn leave_full_screen_then_hide(&self) {
            self.calls.borrow_mut().push("leave full screen, then hide");
        }
    }

    fn close(label: &'static str, full_screen: bool) -> Vec<&'static str> {
        let window = FakeWindow {
            label,
            full_screen,
            calls: std::cell::RefCell::default(),
        };
        close_requested(&window, || window.calls.borrow_mut().push("prevent"));
        window.calls.into_inner()
    }

    #[test]
    fn a_close_request_is_prevented_and_the_window_hides() {
        assert_eq!(close(MAIN, false), ["prevent", "hide"]);
        assert_eq!(
            close(MAIN, true),
            ["prevent", "leave full screen, then hide"]
        );
        assert!(close("other", false).is_empty());
    }

    fn event(id: [u8; 4], reason: Option<[u8; 4]>) -> LaunchEvent {
        LaunchEvent {
            id: code(id),
            reason: reason.map(code),
        }
    }

    #[test]
    fn the_dock_icon_shows_before_the_window_and_goes_after_it() {
        assert_eq!(OPEN.first(), Some(&Step::Dock(Dock::Shown)));
        assert!(OPEN.contains(&Step::Show) && OPEN.contains(&Step::Focus));
        assert_eq!(HIDE.last(), Some(&Step::Dock(Dock::Hidden)));
        assert_eq!(HIDE.first(), Some(&Step::Hide));
        // Nothing else switches the policy.
        let docks = |steps: &[Step]| {
            steps
                .iter()
                .filter(|step| matches!(step, Step::Dock(_)))
                .count()
        };
        assert_eq!(docks(&OPEN), 1);
        assert_eq!(docks(&HIDE), 1);
    }

    #[test]
    fn only_a_login_launch_keeps_the_window_hidden() {
        assert_eq!(
            Launch::from_event(Some(event(*b"oapp", Some(*b"lgit")))),
            Launch::Login
        );
        assert!(!Launch::Login.shows_window());

        for opened in [
            event(*b"oapp", None),
            event(*b"oapp", Some(*b"ilpb")),
            event(*b"odoc", Some(*b"lgit")),
        ] {
            assert_eq!(Launch::from_event(Some(opened)), Launch::Opened);
        }
        assert!(Launch::Opened.shows_window());
        assert_eq!(Launch::from_event(None), Launch::Direct);
        assert!(Launch::Direct.shows_window());
    }

    #[test]
    fn four_character_codes_read_as_text() {
        assert_eq!(four_cc(code(*b"lgit")), "lgit");
        assert_eq!(four_cc(1), "????");
    }
}
