//! The macOS calls Tauri does not wrap: where the app runs from, the Apple event that launched it,
//! the end of a full screen exit, the login item (`SMAppService`), the popover's corners, the
//! Control key, the app that was in front of it, selecting a file in Finder, and opening a link.
//! The workspace denies `unsafe_code`; this module and the notification center
//! ([`crate::notify`]'s `center.rs`) are the only places that allow it, because the
//! `ServiceManagement`, notification observer and `UserNotifications` bindings and `AppKit`
//! messages are `unsafe`. Keep it small: the decisions live in [`crate::login_item`],
//! [`crate::window`], [`crate::popover`] and [`crate::links`], which test them without macOS.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, class, msg_send};
use objc2_foundation::{
    NSAppleEventManager, NSBundle, NSError, NSNotification, NSNotificationCenter, NSOperationQueue,
    NSString,
};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use crate::login_item::{Service, ServiceStatus};
use crate::window::LaunchEvent;

/// Whether the app runs from an `.app` bundle. `pnpm tauri dev` runs a bare executable from
/// `target/debug`, where `SMAppService.mainApp` reports `notFound` and cannot register.
#[must_use]
pub fn in_app_bundle() -> bool {
    crate::login_item::is_app_bundle(std::path::Path::new(
        &NSBundle::mainBundle().bundlePath().to_string(),
    ))
}

/// Whether the main bundle has a bundle identifier, which `UNUserNotificationCenter` needs besides
/// an `.app` bundle: without one it raises the same exception as outside a bundle.
#[must_use]
pub fn has_bundle_identifier() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// The Apple event being handled, read while the app finishes launching: the launch's `oapp`
/// event and its `prdt` (`keyAEPropData`) parameter, which names why macOS opened the app (`lgit`
/// for a login item, `ilpb` for a notification click, nothing for Finder or `open`). `AppKit` sends
/// an `oapp` with no reason even to a bare executable run from a shell (`pnpm tauri dev`). `None`
/// when no Apple event is being handled. Only the main thread handles Apple events.
#[must_use]
pub fn launch_event(_main_thread: MainThreadMarker) -> Option<LaunchEvent> {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    let reason = event
        .paramDescriptorForKeyword(u32::from_be_bytes(*b"prdt"))
        .map(|reason| reason.enumCodeValue())
        .filter(|&code| code != 0);
    Some(LaunchEvent {
        id: event.eventID(),
        reason,
    })
}

/// A notification observer's token.
type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

/// Calls `then` once, on the main thread, when the window `ns_window` (an `NSWindow`, as Tauri's
/// `ns_window()` hands it out) has left full screen: `NSWindowDidExitFullScreenNotification`,
/// after the animation. Register it before asking the window to leave full screen.
pub fn after_leaving_full_screen(
    _main_thread: MainThreadMarker,
    ns_window: *mut c_void,
    then: impl FnOnce() + 'static,
) {
    let Some(window) = NonNull::new(ns_window.cast::<AnyObject>()) else {
        return;
    };
    // SAFETY: Tauri hands out its live `NSWindow`; the reference is only used for this call.
    let window: &AnyObject = unsafe { window.as_ref() };
    let center = NSNotificationCenter::defaultCenter();
    let name = NSString::from_str("NSWindowDidExitFullScreenNotification");
    let then = RefCell::new(Some(then));
    // The observer token, so the block can remove its own observer the first time it runs.
    let token: Rc<RefCell<Option<Observer>>> = Rc::default();
    let own_token = Rc::clone(&token);
    let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
        if let Some(observer) = own_token.borrow_mut().take() {
            // SAFETY: removes the observer this block was registered with.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer.as_ref()) };
        }
        if let Some(then) = then.borrow_mut().take() {
            then();
        }
    });
    // SAFETY: `window` is an `NSWindow`; the main queue runs the block on the main thread, the
    // only thread that touches what it captures.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(&name),
            Some(window),
            Some(&NSOperationQueue::mainQueue()),
            &block,
        )
    };
    *token.borrow_mut() = Some(observer);
}

/// `SMAppService.mainApp`: the app itself as a login item, listed under System Settings ›
/// General › Login Items & Extensions. Each call asks for the service anew, so the type is `Send`.
#[derive(Debug, Clone, Copy)]
pub struct MainAppService;

impl Service for MainAppService {
    fn status(&self) -> ServiceStatus {
        // SAFETY: `mainAppService` and `status` take no arguments and return an owned object or
        // a plain value; they may be called from any thread.
        let status = unsafe { SMAppService::mainAppService().status() };
        match status {
            SMAppServiceStatus::NotRegistered => ServiceStatus::NotRegistered,
            SMAppServiceStatus::Enabled => ServiceStatus::Enabled,
            SMAppServiceStatus::RequiresApproval => ServiceStatus::RequiresApproval,
            SMAppServiceStatus::NotFound => ServiceStatus::NotFound,
            other => ServiceStatus::Unknown(other.0),
        }
    }

    fn register(&self) -> Result<(), String> {
        // SAFETY: as in `status`; the error, if any, is an owned `NSError`.
        unsafe { SMAppService::mainAppService().registerAndReturnError() }
            .map_err(|error| describe(&error))
    }

    fn unregister(&self) -> Result<(), String> {
        // SAFETY: as in `register`.
        unsafe { SMAppService::mainAppService().unregisterAndReturnError() }
            .map_err(|error| describe(&error))
    }

    fn open_settings(&self) {
        // SAFETY: a class method with no arguments.
        unsafe { SMAppService::openSystemSettingsLoginItems() };
    }
}

/// An `NSError` in words: its description, domain and code.
pub fn describe(error: &NSError) -> String {
    format!(
        "{} ({} {})",
        error.localizedDescription(),
        error.domain(),
        error.code()
    )
}

/// Rounds the corners of the window `ns_window` (an `NSWindow`, as Tauri's `ns_window()` hands it
/// out) to the popover's 12 px, keeping its shadow: the window is made clear and its content view
/// clips the webview to a rounded layer. Plain `AppKit`, so no private API is needed. False when
/// the window or its content view is missing.
pub fn round_corners(_main_thread: MainThreadMarker, ns_window: *mut c_void) -> bool {
    /// The popover's corner radius, as on the board (`--radius-lg`).
    const RADIUS: f64 = 12.0;
    let Some(window) = NonNull::new(ns_window.cast::<AnyObject>()) else {
        return false;
    };
    // SAFETY: Tauri hands out its live `NSWindow`, used on the main thread for these calls. Each
    // message is a documented `NSWindow`, `NSView` or `CALayer` one with the argument types
    // written here.
    unsafe {
        let window: &AnyObject = window.as_ref();
        let Some(view): Option<Retained<AnyObject>> = msg_send![window, contentView] else {
            return false;
        };
        let clear: Retained<AnyObject> = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![window, setOpaque: false];
        let _: () = msg_send![window, setBackgroundColor: &*clear];
        let _: () = msg_send![&*view, setWantsLayer: true];
        let Some(layer): Option<Retained<AnyObject>> = msg_send![&*view, layer] else {
            return false;
        };
        let _: () = msg_send![&*layer, setCornerRadius: RADIUS];
        let _: () = msg_send![&*layer, setMasksToBounds: true];
        let _: () = msg_send![window, setHasShadow: true];
        let _: () = msg_send![window, invalidateShadow];
    }
    true
}

/// Where the pointer is now, in `AppKit`'s coordinates: points from the bottom left of the main
/// display (`NSEvent.mouseLocation`). On a click on the menu bar item, it is on the item.
#[must_use]
pub fn mouse_location() -> (f64, f64) {
    // SAFETY: a class property returning a plain `NSPoint`; it may be read from any thread.
    let point: objc2_foundation::NSPoint = unsafe { msg_send![class!(NSEvent), mouseLocation] };
    (point.x, point.y)
}

/// Whether the Control key is held now (`NSEvent.modifierFlags`): a Control-click on the menu bar
/// item shows its menu, as a right click does. Read when the click is handled, a moment after it
/// happened: Tauri's click event does not carry the click's own modifier flags.
#[must_use]
pub fn control_key_down() -> bool {
    /// `NSEventModifierFlagControl`.
    const CONTROL: usize = 1 << 18;
    // SAFETY: a class property returning a plain `NSUInteger`; it may be read from any thread.
    let flags: usize = unsafe { msg_send![class!(NSEvent), modifierFlags] };
    flags & CONTROL != 0
}

thread_local! {
    /// The app that was in front when the popover opened, when it was not Nakama. Only the main
    /// thread touches it.
    static FRONT_APP: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Remembers the app in front (an `NSRunningApplication`), unless it is Nakama, so Esc in the
/// popover can give it focus back.
pub fn remember_front_app(_main_thread: MainThreadMarker) {
    // SAFETY: `NSWorkspace.sharedWorkspace.frontmostApplication` and its `processIdentifier`, on
    // the main thread.
    let other = unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let front: Option<Retained<AnyObject>> = msg_send![&*workspace, frontmostApplication];
        front.filter(|app| {
            let pid: i32 = msg_send![&**app, processIdentifier];
            u32::try_from(pid).ok() != Some(std::process::id())
        })
    };
    FRONT_APP.with_borrow_mut(|front| *front = other);
}

/// Forgets the app [`remember_front_app`] kept: the user went somewhere else.
pub fn forget_front_app(_main_thread: MainThreadMarker) {
    FRONT_APP.with_borrow_mut(|front| *front = None);
}

/// Gives focus back to the app [`remember_front_app`] kept, once: Nakama yields its activation to
/// it (macOS 14's cooperative activation) and activates it. Does nothing when Nakama was in front.
pub fn return_to_front_app(_main_thread: MainThreadMarker) {
    let Some(app) = FRONT_APP.with_borrow_mut(Option::take) else {
        return;
    };
    // SAFETY: `NSApplication.sharedApplication`, `yieldActivationToApplication:` (macOS 14) and
    // `NSRunningApplication.activateWithOptions:`, on the main thread, with the retained app.
    let activated: bool = unsafe {
        let nakama: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*nakama, yieldActivationToApplication: &*app];
        msg_send![&*app, activateWithOptions: 0_usize]
    };
    if !activated {
        tracing::debug!("the app in front before the popover did not take focus back");
    }
}

/// Selects the file at `path` in a Finder window (`NSWorkspace`'s
/// `selectFile:inFileViewerRootedAtPath:`, with no root, so Finder opens its folder). Opens
/// nothing. Whether Finder showed it.
pub fn select_in_finder(_main_thread: MainThreadMarker, path: &std::path::Path) -> bool {
    let file = NSString::from_str(&path.to_string_lossy());
    let root = NSString::from_str("");
    // SAFETY: `NSWorkspace.sharedWorkspace` and `selectFile:inFileViewerRootedAtPath:`, with two
    // retained strings, on the main thread.
    unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*workspace, selectFile: &*file, inFileViewerRootedAtPath: &*root]
    }
}

/// Opens `url` in the app the user chose for it, such as the browser or the mail app
/// (`NSWorkspace`'s `openURL:`). The caller checks the scheme first. Whether it opened.
pub fn open_url(_main_thread: MainThreadMarker, url: &str) -> bool {
    let text = NSString::from_str(url);
    // SAFETY: `+[NSURL URLWithString:]` with a retained string, which returns nil for a string it
    // cannot parse; then `NSWorkspace.sharedWorkspace` and `openURL:` with that URL, on the main
    // thread.
    unsafe {
        let parsed: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*text];
        let Some(parsed) = parsed else {
            return false;
        };
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        msg_send![&*workspace, openURL: &*parsed]
    }
}
