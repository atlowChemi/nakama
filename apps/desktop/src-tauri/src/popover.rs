//! The menu bar popover (SHL-5, PRD 06 FR-5): the Needs you list, opened by a left click on the
//! menu bar item. As SHL-D1 draws it and SHL-P1 found it to work:
//!
//! - **A webview window.** `popover` in `tauri.conf.json`: borderless, always on top, on every
//!   Space, created hidden at launch, so its page (`popover.html`) is loaded and live before the
//!   first click. Its corners are rounded through `AppKit` ([`crate::macos::round_corners`]).
//! - **Clicks** ([`route_click`]). A left click toggles the popover. A right click shows the native
//!   menu (Open Nakama, Quit), which the menu bar item does itself; a Control-click shows it too.
//! - **Size and place** ([`place`]). 380 px wide; as tall as its rows, which the page reports
//!   ([`popover_resize`]), up to 640 px or the screen height minus 40, past which the page's list
//!   scrolls. It opens 6 px under the menu bar, centred on the icon and kept 8 px from the screen's
//!   edges. The icon's place comes from the click event, not `TrayIcon::rect`, which may describe
//!   another display's menu bar (SHL-P1).
//! - **Hide on blur, once focused** ([`Visibility`]). A click elsewhere closes it, but only after
//!   it has had focus once: an activation macOS refuses would otherwise close it at once (SHL-P1).
//!   The click on the icon that took its focus does not open it again.
//! - **Closing.** Esc ([`popover_close`]) hides it and gives focus back to the app that was in
//!   front; opening a session, Connect or Nakama itself ([`popover_open`]) hides it and opens the
//!   window ([`crate::destination`]).

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use specta::Type;
use tauri::tray::{MouseButton, MouseButtonState};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Runtime, WebviewWindow};
use tauri_specta::Event;

use crate::destination::{self, Destination};

/// The popover window's label, in `tauri.conf.json`.
pub const POPOVER: &str = "popover";

/// Its width, in points.
pub const WIDTH: f64 = 380.0;
/// The tallest it gets, in points, on a screen with room for it.
pub const MAX_HEIGHT: f64 = 640.0;
/// How much shorter than the screen it stays at most.
pub const SCREEN_ROOM: f64 = 40.0;
/// The gap between the menu bar and its top.
pub const GAP: f64 = 6.0;
/// How far it stays from the screen's edges.
pub const EDGE: f64 = 8.0;
/// Its height before the page has reported one.
pub const INITIAL_HEIGHT: f64 = 200.0;
/// The shortest it gets, so a page that reports nothing useful still shows its header and footer.
pub const MIN_HEIGHT: f64 = 120.0;
/// A click on the icon this soon after a click elsewhere closed the popover is that same click:
/// the mouse down took its focus and closed it, and the mouse up would open it again.
pub const BLUR_CLICK: Duration = Duration::from_millis(400);

/// A rectangle in points (logical pixels) on the desktop, from the top left of the main display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// `self` in points from physical pixels at `scale`.
    #[must_use]
    pub fn scaled(&self, scale: f64) -> Self {
        Self {
            x: self.x / scale,
            y: self.y / scale,
            width: self.width / scale,
            height: self.height / scale,
        }
    }
}

/// One display, in points: all of it, and the part below the menu bar and beside the Dock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub frame: Bounds,
    pub work_area: Bounds,
}

/// A display as Tauri reports it: in physical pixels, with its scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub frame: Bounds,
    pub work_area: Bounds,
    pub scale: f64,
}

impl Display {
    fn screen(&self) -> Screen {
        Screen {
            frame: self.frame.scaled(self.scale),
            work_area: self.work_area.scaled(self.scale),
        }
    }
}

/// The main display's height in points: the display at the desktop's origin, which `AppKit`
/// measures its coordinates from.
fn main_height(displays: &[Display]) -> Option<f64> {
    displays
        .iter()
        .map(Display::screen)
        .find(|screen| screen.frame.x == 0.0 && screen.frame.y == 0.0)
        .map(|screen| screen.frame.height)
}

/// A point in `AppKit`'s coordinates (points from the bottom left of the main display, as
/// `NSEvent.mouseLocation` gives it) in the desktop's: points from the top left of the main
/// display. `None` when no display is at the origin.
#[must_use]
pub fn from_appkit(x: f64, y: f64, displays: &[Display]) -> Option<(f64, f64)> {
    main_height(displays).map(|height| (x, height - y))
}

/// Where the icon a click came from is, in points, and the screen it is on.
///
/// The click's rect is in physical pixels: the status item's points times its own display's
/// scale. Tauri also gives each display's frame in pixels at that display's own scale, so with
/// displays of different scales one pixel value can fall on more than one of them. The pointer,
/// in points (`pointer`, from [`from_appkit`]), says which one was clicked: it is on the icon.
/// Without it, the first display whose frame holds the icon's centre at its own scale is taken.
/// `None` when no display holds it.
#[must_use]
pub fn locate(
    icon: Bounds,
    displays: &[Display],
    pointer: Option<(f64, f64)>,
) -> Option<(Bounds, Screen)> {
    let on = |display: &Display| {
        let point = icon.scaled(display.scale);
        let screen = display.screen();
        let (x, y) = pointer.unwrap_or((point.x + point.width / 2.0, point.y + point.height / 2.0));
        screen.frame.contains(x, y).then_some((point, screen))
    };
    displays.iter().find_map(on)
}

/// The tallest the popover may be on `screen` when its top is at `top`: [`MAX_HEIGHT`], the
/// screen height minus [`SCREEN_ROOM`], and what is left above the work area's bottom edge.
#[must_use]
pub fn max_height(screen: &Screen, top: f64) -> f64 {
    MAX_HEIGHT
        .min(screen.frame.height - SCREEN_ROOM)
        .min(screen.work_area.bottom() - EDGE - top)
        .max(MIN_HEIGHT)
}

/// The popover's place for an `icon` on `screen` (both in points), holding `content` points of
/// rows, header and footer.
#[must_use]
pub fn place(icon: Bounds, screen: &Screen, content: f64) -> Bounds {
    let top = icon.bottom().max(screen.frame.y) + GAP;
    let centred = icon.x + icon.width / 2.0 - WIDTH / 2.0;
    let left_most = screen.frame.x + EDGE;
    let right_most = screen.frame.right() - EDGE - WIDTH;
    // A screen narrower than the popover keeps its left edge.
    let x = centred.min(right_most).max(left_most);
    let height = content.max(MIN_HEIGHT).min(max_height(screen, top));
    Bounds {
        x,
        y: top,
        width: WIDTH,
        height,
    }
}

/// What a click on the menu bar item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Opens the popover, or closes it.
    TogglePopover,
    /// Shows the native menu.
    ShowMenu,
    /// Nothing: a button pressed, or a right click, whose menu the item shows itself.
    Nothing,
}

/// What a click does, by its `button` and `state` and whether Control was held: a left click
/// (on release) toggles the popover, a Control-click shows the menu. A right click shows the menu
/// too, but the menu bar item does that itself, on the press.
#[must_use]
pub fn route_click(button: MouseButton, state: MouseButtonState, control: bool) -> TrayAction {
    match (button, state) {
        (MouseButton::Left, MouseButtonState::Up) if control => TrayAction::ShowMenu,
        (MouseButton::Left, MouseButtonState::Up) => TrayAction::TogglePopover,
        _ => TrayAction::Nothing,
    }
}

/// What a toggle does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Show,
    Hide,
    /// The click that closed it, through its focus: it stays closed.
    Stay,
}

/// Whether the popover is shown, and what the focus rule needs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Visibility {
    shown: bool,
    /// Whether it has had focus since it was last shown.
    had_focus: bool,
    /// When losing focus last closed it.
    blurred_at: Option<Instant>,
}

impl Visibility {
    /// A click on the icon at `now`.
    pub fn toggle(&mut self, now: Instant) -> Toggle {
        if self.shown {
            self.hide();
            return Toggle::Hide;
        }
        let blurred = self.blurred_at.take();
        if blurred.is_some_and(|at| now.saturating_duration_since(at) < BLUR_CLICK) {
            return Toggle::Stay;
        }
        self.shown = true;
        self.had_focus = false;
        Toggle::Show
    }

    /// The popover gained or lost focus at `now`; true when it should hide: it lost focus after
    /// having had it since it was shown.
    pub fn focus(&mut self, focused: bool, now: Instant) -> bool {
        if focused {
            self.had_focus |= self.shown;
            return false;
        }
        if !(self.shown && self.had_focus) {
            return false;
        }
        self.shown = false;
        self.blurred_at = Some(now);
        true
    }

    /// Closed some other way (Esc, Open, the window closed).
    pub fn hide(&mut self) {
        self.shown = false;
        self.had_focus = false;
        self.blurred_at = None;
    }

    #[cfg(test)]
    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.shown
    }
}

/// The popover's state, kept in Tauri's state.
#[derive(Debug)]
pub struct Popover {
    visibility: Mutex<Visibility>,
    /// The height the page last asked for, in points.
    content: Mutex<f64>,
    /// The icon and screen it last opened at, so a new height keeps its place.
    anchor: Mutex<Option<(Bounds, Screen)>>,
}

impl Default for Popover {
    fn default() -> Self {
        Self {
            visibility: Mutex::new(Visibility::default()),
            content: Mutex::new(INITIAL_HEIGHT),
            anchor: Mutex::new(None),
        }
    }
}

impl Popover {
    fn visibility(&self) -> std::sync::MutexGuard<'_, Visibility> {
        self.visibility
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn content(&self) -> f64 {
        *self.content.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn anchor(&self) -> Option<(Bounds, Screen)> {
        *self.anchor.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The popover was shown: its page moves focus to the first row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct PopoverShown;

/// Keeps the popover's state. Call it in `setup()`; the window itself comes from
/// `tauri.conf.json`.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    app.manage(Popover::default());
    #[cfg(target_os = "macos")]
    if let Some(window) = app.get_webview_window(POPOVER) {
        let rounded = window.ns_window().map(|ns_window| {
            objc2::MainThreadMarker::new()
                .is_some_and(|main_thread| crate::macos::round_corners(main_thread, ns_window))
        });
        if !matches!(rounded, Ok(true)) {
            tracing::warn!("could not round the popover's corners");
        }
    }
}

/// Answers a click on the menu bar item at `icon` (physical pixels, from the click event).
pub fn clicked<R: Runtime>(
    app: &AppHandle<R>,
    button: MouseButton,
    state: MouseButtonState,
    icon: tauri::Rect,
) {
    #[cfg(target_os = "macos")]
    let control = crate::macos::control_key_down();
    #[cfg(not(target_os = "macos"))]
    let control = false;
    match route_click(button, state, control) {
        TrayAction::TogglePopover => toggle(app, icon),
        TrayAction::ShowMenu => crate::tray::show_menu(app),
        TrayAction::Nothing => {}
    }
}

fn physical(rect: tauri::Rect) -> Bounds {
    // Already physical on macOS (tray-icon); a logical one is taken at a scale of 1.
    let position = rect.position.to_physical::<f64>(1.0);
    let size = rect.size.to_physical::<f64>(1.0);
    Bounds {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    }
}

fn displays<R: Runtime>(app: &AppHandle<R>) -> Vec<Display> {
    let monitors = app.available_monitors().unwrap_or_else(|error| {
        tracing::warn!(%error, "could not list the displays");
        Vec::new()
    });
    monitors
        .iter()
        .map(|monitor| {
            let work = monitor.work_area();
            Display {
                frame: Bounds {
                    x: f64::from(monitor.position().x),
                    y: f64::from(monitor.position().y),
                    width: f64::from(monitor.size().width),
                    height: f64::from(monitor.size().height),
                },
                work_area: Bounds {
                    x: f64::from(work.position.x),
                    y: f64::from(work.position.y),
                    width: f64::from(work.size.width),
                    height: f64::from(work.size.height),
                },
                scale: monitor.scale_factor(),
            }
        })
        .collect()
}

fn set_bounds<R: Runtime>(window: &WebviewWindow<R>, bounds: Bounds) {
    let result = window
        .set_size(LogicalSize::new(bounds.width, bounds.height))
        .and_then(|()| window.set_position(LogicalPosition::new(bounds.x, bounds.y)));
    if let Err(error) = result {
        tracing::warn!(%error, "could not place the popover");
    }
}

fn toggle<R: Runtime>(app: &AppHandle<R>, icon: tauri::Rect) {
    let (Some(state), Some(window)) = (app.try_state::<Popover>(), app.get_webview_window(POPOVER))
    else {
        return;
    };
    let toggled = state.visibility().toggle(Instant::now());
    match toggled {
        Toggle::Stay => {}
        // As Esc does: the app that was in front gets focus back.
        Toggle::Hide => hide(app, true),
        Toggle::Show => {
            let displays = displays(app);
            #[cfg(target_os = "macos")]
            let pointer = {
                let (x, y) = crate::macos::mouse_location();
                from_appkit(x, y, &displays)
            };
            #[cfg(not(target_os = "macos"))]
            let pointer = None;
            let anchor = locate(physical(icon), &displays, pointer);
            *state.anchor.lock().unwrap_or_else(PoisonError::into_inner) = anchor;
            if let Some((icon, screen)) = anchor {
                set_bounds(&window, place(icon, &screen, state.content()));
            } else {
                tracing::warn!(
                    "no display holds the menu bar icon; the popover opens where it was"
                );
            }
            #[cfg(target_os = "macos")]
            if let Some(main_thread) = objc2::MainThreadMarker::new() {
                crate::macos::remember_front_app(main_thread);
            }
            let result = window.show().and_then(|()| window.set_focus());
            if let Err(error) = result {
                tracing::warn!(%error, "could not show the popover");
            }
            if let Err(error) = PopoverShown.emit_to(app, POPOVER) {
                tracing::warn!(%error, "could not send popover_shown to the popover");
            }
        }
    }
}

fn hide_window<R: Runtime>(window: &WebviewWindow<R>) {
    if let Err(error) = window.hide() {
        tracing::warn!(%error, "could not hide the popover");
    }
}

/// Hides the popover. With `refocus`, gives focus back to the app that was in front when it
/// opened (Esc); otherwise focus goes where the user or Nakama sends it.
pub fn hide<R: Runtime>(app: &AppHandle<R>, refocus: bool) {
    if let Some(state) = app.try_state::<Popover>() {
        state.visibility().hide();
    }
    if let Some(window) = app.get_webview_window(POPOVER) {
        hide_window(&window);
    }
    #[cfg(target_os = "macos")]
    {
        let queued = app.run_on_main_thread(move || {
            if let Some(main_thread) = objc2::MainThreadMarker::new() {
                if refocus {
                    crate::macos::return_to_front_app(main_thread);
                } else {
                    crate::macos::forget_front_app(main_thread);
                }
            }
        });
        if let Err(error) = queued {
            tracing::warn!(%error, "could not queue giving focus back");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = refocus;
}

/// The popover's own window events: it hides when it loses focus after having had it, and closing
/// it (⌘W) hides it. True when the event was the popover's.
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &tauri::WindowEvent) -> bool {
    if window.label() != POPOVER {
        return false;
    }
    let app = window.app_handle();
    match event {
        tauri::WindowEvent::Focused(focused) => {
            let blurred = app
                .try_state::<Popover>()
                .is_some_and(|state| state.visibility().focus(*focused, Instant::now()));
            if blurred {
                if let Err(error) = window.hide() {
                    tracing::warn!(%error, "could not hide the popover");
                }
                // A click in another app made it active: focus stays there. A click that made no
                // app active (on the menu bar icon itself) leaves Nakama active with no window:
                // the app that was in front gets focus back, as with Esc. Queued, so the click's
                // activation has happened by then.
                #[cfg(target_os = "macos")]
                {
                    let queued = app.run_on_main_thread(|| {
                        if let Some(main_thread) = objc2::MainThreadMarker::new() {
                            if crate::macos::nakama_is_active(main_thread) {
                                crate::macos::return_to_front_app(main_thread);
                            } else {
                                crate::macos::forget_front_app(main_thread);
                            }
                        }
                    });
                    if let Err(error) = queued {
                        tracing::warn!(%error, "could not queue giving focus back");
                    }
                }
            }
        }
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(app, true);
        }
        _ => {}
    }
    true
}

/// Closes the popover and gives focus back to the app that was in front (Esc).
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
pub fn popover_close<R: Runtime>(app: AppHandle<R>) {
    hide(&app, true);
}

/// Closes the popover and opens the window: on `destination` when one is given (a session,
/// Connect), else as it was (Open Nakama, ⌘O).
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
pub fn popover_open<R: Runtime>(app: AppHandle<R>, destination: Option<Destination>) {
    hide(&app, false);
    destination::open(&app, destination);
}

/// Quits Nakama (the popover's Quit Nakama).
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
pub fn popover_quit<R: Runtime>(app: AppHandle<R>) {
    // Through `ExitRequested` and `Exit`, which flush state.
    app.exit(0);
}

/// The page's height, in points: header, rows and footer at their natural size. The popover takes
/// it, up to its limit (see [`place`]), keeping its top where it is.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
pub fn popover_resize<R: Runtime>(app: AppHandle<R>, height: f64) {
    if !height.is_finite() || height <= 0.0 {
        return;
    }
    let Some(state) = app.try_state::<Popover>() else {
        return;
    };
    *state.content.lock().unwrap_or_else(PoisonError::into_inner) = height;
    let (Some((icon, screen)), Some(window)) = (state.anchor(), app.get_webview_window(POPOVER))
    else {
        return;
    };
    set_bounds(&window, place(icon, &screen, height));
}

#[cfg(test)]
mod tests;
