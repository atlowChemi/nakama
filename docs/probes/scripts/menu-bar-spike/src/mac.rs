//! Direct AppKit, ServiceManagement and UserNotifications calls the Tauri plugins do not cover.

use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSAppleEventManager, NSArray, NSBundle, NSError, NSSet, NSString};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use serde_json::{Value, json};

use crate::log;

pub fn bundle_info() -> (Option<String>, String) {
    let b = NSBundle::mainBundle();
    (
        b.bundleIdentifier().map(|s| s.to_string()),
        b.bundlePath().to_string(),
    )
}

fn in_app_bundle() -> bool {
    bundle_info().1.ends_with(".app")
}

pub fn activation_policy() -> &'static str {
    let Some(mtm) = MainThreadMarker::new() else {
        return "not on main thread";
    };
    match NSApplication::sharedApplication(mtm).activationPolicy() {
        NSApplicationActivationPolicy::Regular => "regular",
        NSApplicationActivationPolicy::Accessory => "accessory",
        NSApplicationActivationPolicy::Prohibited => "prohibited",
        _ => "other",
    }
}

/// What ⌘Q, the Dock's Quit and a logout's quit Apple event end in.
pub fn terminate() {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        // Scheduled on the run loop, so it runs outside tao's event callback like a menu
        // click does; calling terminate: inside the callback deadlocks on tao's handler lock.
        // SAFETY: performSelector:withObject:afterDelay: with a selector NSApplication has.
        let _: () = unsafe {
            msg_send![&*app, performSelector: objc2::sel!(terminate:), withObject: None::<&NSObject>, afterDelay: 0.0f64]
        };
    }
}

/// The CGWindowID of a Tauri window's NSWindow, for `screencapture -l`.
pub fn window_number(ns_window: *mut std::ffi::c_void) -> isize {
    // SAFETY: Tauri hands out its live NSWindow pointer.
    let w: &objc2_app_kit::NSWindow = unsafe { &*ns_window.cast() };
    w.windowNumber()
}

fn fourcc(v: u32) -> String {
    String::from_utf8_lossy(&v.to_be_bytes()).into_owned()
}

/// The Apple event that launched the app, if any: a login item launch is an `oapp` event whose
/// `prdt` parameter is `lgit` (keyAELaunchedAsLogInItem). launchd (a LaunchAgent) sends none.
pub fn launch_apple_event() -> String {
    let mgr = NSAppleEventManager::sharedAppleEventManager();
    let Some(ev) = mgr.currentAppleEvent() else {
        return "none".into();
    };
    let prop = ev
        .paramDescriptorForKeyword(u32::from_be_bytes(*b"prdt"))
        .map_or_else(|| "-".into(), |p| fourcc(p.enumCodeValue()));
    format!("event {} prdt {prop}", fourcc(ev.eventID()))
}

// ---- SMAppService (login item) ---------------------------------------------------------------

fn sm_status_name(s: SMAppServiceStatus) -> &'static str {
    match s {
        SMAppServiceStatus::NotRegistered => "notRegistered",
        SMAppServiceStatus::Enabled => "enabled",
        SMAppServiceStatus::RequiresApproval => "requiresApproval",
        SMAppServiceStatus::NotFound => "notFound",
        _ => "other",
    }
}

fn err_json(e: &NSError) -> Value {
    json!({ "domain": e.domain().to_string(), "code": e.code(), "message": e.localizedDescription().to_string() })
}

pub fn smapp(action: &str) -> Value {
    // SAFETY: plain ServiceManagement calls on the main app's own service.
    unsafe {
        let svc = SMAppService::mainAppService();
        let result = match action {
            "register" => svc.registerAndReturnError().map_err(|e| err_json(&e)),
            "unregister" => svc.unregisterAndReturnError().map_err(|e| err_json(&e)),
            "open-settings" => {
                SMAppService::openSystemSettingsLoginItems();
                Ok(())
            }
            _ => Ok(()),
        };
        json!({ "action": action, "result": result.err(), "status": sm_status_name(svc.status()) })
    }
}

// ---- UserNotifications -------------------------------------------------------------------------

type OnResponse = Box<dyn Fn(String, String) + Send + Sync>;
static ON_RESPONSE: OnceLock<OnResponse> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MenuBarSpikeNotificationDelegate"]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            notification: &UNNotification,
            handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            log!(
                "UN willPresent {} (app in front): show banner anyway",
                notification.request().identifier()
            );
            handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            handler: &block2::DynBlock<dyn Fn()>,
        ) {
            let id = response.notification().request().identifier().to_string();
            let action = response.actionIdentifier().to_string();
            if let Some(cb) = ON_RESPONSE.get() {
                cb(id, action);
            }
            handler.call(());
        }
    }
);

impl NotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// Sets the delegate (and the "needs-you" category) when running from an `.app` bundle.
/// Outside a bundle `currentNotificationCenter` raises, so it is skipped unless forced.
pub fn install_notification_delegate(cb: impl Fn(String, String) + Send + Sync + 'static) {
    let _ = ON_RESPONSE.set(Box::new(cb));
    if !in_app_bundle() && std::env::var("SPIKE_UN_FORCE").is_err() {
        log!(
            "UN: not in an .app bundle ({}), delegate not installed",
            bundle_info().1
        );
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let delegate = NotificationDelegate::new();
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center holds the delegate weakly; keep it for the life of the process.
    std::mem::forget(delegate);

    let allow = UNNotificationAction::actionWithIdentifier_title_options(
        &NSString::from_str("allow"),
        &NSString::from_str("Allow once"),
        UNNotificationActionOptions::empty(),
    );
    let deny = UNNotificationAction::actionWithIdentifier_title_options(
        &NSString::from_str("deny"),
        &NSString::from_str("Deny"),
        UNNotificationActionOptions::Destructive,
    );
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str("needs-you"),
        &NSArray::from_retained_slice(&[allow, deny]),
        &NSArray::new(),
        UNNotificationCategoryOptions::CustomDismissAction,
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));
    log!("UN: delegate and category installed");
}

fn auth_name(s: isize) -> &'static str {
    match s {
        0 => "notDetermined",
        1 => "denied",
        2 => "authorized",
        3 => "provisional",
        4 => "ephemeral",
        _ => "other",
    }
}

pub fn un(action: &str, session: &str) -> Value {
    if !in_app_bundle() && std::env::var("SPIKE_UN_FORCE").is_err() {
        return json!({ "error": "not running from an .app bundle", "bundlePath": bundle_info().1 });
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let (tx, rx) = mpsc::channel::<Value>();
    match action {
        "request" => {
            let block = RcBlock::new(move |granted: Bool, err: *mut NSError| {
                // SAFETY: the error pointer is null or a valid NSError for this call.
                let err = unsafe { err.as_ref() }.map(err_json);
                let _ = tx.send(json!({ "granted": granted.as_bool(), "error": err }));
            });
            center.requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert
                    | UNAuthorizationOptions::Sound
                    | UNAuthorizationOptions::Badge,
                &block,
            );
        }
        "send" => {
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str("Session needs you"));
            content.setBody(&NSString::from_str(&format!(
                "{session} asks to run a command"
            )));
            content.setCategoryIdentifier(&NSString::from_str("needs-you"));
            content.setThreadIdentifier(&NSString::from_str(session));
            content.setSound(Some(&UNNotificationSound::defaultSound()));
            // The request id is the attention id: adding the same id again replaces the
            // notification instead of stacking a second one.
            let req = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&format!("{session}:attention-1")),
                &content,
                None,
            );
            let block = RcBlock::new(move |err: *mut NSError| {
                // SAFETY: as above.
                let err = unsafe { err.as_ref() }.map(err_json);
                let _ = tx.send(json!({ "added": err.is_none(), "error": err }));
            });
            center.addNotificationRequest_withCompletionHandler(&req, Some(&block));
        }
        _ => {
            let block = RcBlock::new(move |s: std::ptr::NonNull<UNNotificationSettings>| {
                // SAFETY: the settings object is valid for the duration of the callback.
                let s = unsafe { s.as_ref() };
                let _ = tx.send(json!({
                    "authorizationStatus": auth_name(s.authorizationStatus().0),
                    "alertSetting": s.alertSetting().0,
                    "alertStyle": s.alertStyle().0,
                }));
            });
            center.getNotificationSettingsWithCompletionHandler(&block);
        }
    }
    rx.recv_timeout(Duration::from_secs(60))
        .unwrap_or_else(|_| json!({ "error": "no callback within 60 s" }))
}
