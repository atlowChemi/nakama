//! The macOS calls Tauri does not wrap: where the app runs from, the Apple event that launched it,
//! and the login item (`SMAppService`). The workspace denies `unsafe_code`; this module is the one
//! place that allows it, because the `ServiceManagement` bindings are all `unsafe`. Keep it small: the
//! decisions live in [`crate::login_item`] and [`crate::window`], which test them without macOS.

#![allow(unsafe_code)]

use objc2_foundation::{NSAppleEventManager, NSBundle, NSError};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use crate::login_item::{Service, ServiceStatus};
use crate::window::LaunchEvent;

/// Whether the app runs from an `.app` bundle. `pnpm tauri dev` runs a bare executable from
/// `target/debug`, where `SMAppService.mainApp` reports `notFound` and cannot register.
#[must_use]
pub fn in_app_bundle() -> bool {
    std::path::Path::new(&NSBundle::mainBundle().bundlePath().to_string())
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

/// The Apple event being handled, read while the app finishes launching: the launch's `oapp`
/// event and its `prdt` (`keyAEPropData`) parameter, which names why macOS opened the app (`lgit`
/// for a login item, `ilpb` for a notification click, nothing for Finder or `open`). `AppKit` sends
/// an `oapp` with no reason even to a bare executable run from a shell (`pnpm tauri dev`). `None`
/// when no Apple event is being handled.
#[must_use]
pub fn launch_event() -> Option<LaunchEvent> {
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

fn describe(error: &NSError) -> String {
    format!(
        "{} ({} {})",
        error.localizedDescription(),
        error.domain(),
        error.code()
    )
}
