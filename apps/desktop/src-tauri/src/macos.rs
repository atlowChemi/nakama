//! The macOS calls Tauri does not wrap: where the app runs from, the Apple event that launched it,
//! the end of a full screen exit, and the login item (`SMAppService`). The workspace denies
//! `unsafe_code`; this module and the notification center ([`crate::notify`]'s `center.rs`) are
//! the only places that allow it, because the `ServiceManagement`, notification observer and
//! `UserNotifications` bindings are `unsafe`. Keep it small: the decisions live in
//! [`crate::login_item`] and [`crate::window`], which test them without macOS.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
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
