//! `UNUserNotificationCenter` (SHL-P1): posting, withdrawing, the permission, and the delegate that
//! hears clicks. Every decision lives in [`super::rules`]; this module only talks to macOS, so it
//! allows `unsafe_code` like [`crate::macos`].
//!
//! - **Bundle only.** `currentNotificationCenter` raises an exception and the process aborts
//!   outside an `.app` bundle; [`super::install`] creates this only inside one.
//! - **The delegate** is set while the app launches and lives as long as the process (the center
//!   keeps it weakly). It shows a banner even while Nakama is frontmost (the rules post nothing
//!   while the window has focus), and hands a banner click's session to `on_click`; other
//!   responses (a dismissal) are only acknowledged.
//! - **The session** a click opens is read back from the thread identifier ([`rules::thread_id`]),
//!   so a click after a relaunch, from Notification Center, works without anything kept in memory.

#![allow(unsafe_code)]

use std::ptr::NonNull;
use std::sync::{Mutex, PoisonError};

use block2::{DynBlock, RcBlock};
use nakama_schema::SessionKey;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::rules::{self, Notice};
use super::{Center, NotificationPermission};

/// What a banner click calls, with the notification's session.
type OnClick = Box<dyn Fn(SessionKey) + Send + Sync>;

/// The delegate's state.
struct Ivars {
    on_click: OnClick,
}

define_class!(
    /// The notification center's delegate.
    // SAFETY: `NSObject` has no subclassing requirements, and `Delegate` implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "NakamaNotificationDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods below match the protocol's signatures.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            // SAFETY: a constant string macOS defines.
            let default = unsafe { UNNotificationDefaultActionIdentifier };
            let clicked = *response.actionIdentifier() == *default;
            let thread = response
                .notification()
                .request()
                .content()
                .threadIdentifier()
                .to_string();
            // First, so nothing below can keep macOS waiting.
            completion_handler.call(());
            if clicked {
                if let Some(session) = rules::session_for_thread(&thread) {
                    (self.ivars().on_click)(session);
                } else {
                    tracing::warn!(%thread, "a clicked notification names no session");
                }
            }
        }
    }
);

impl Delegate {
    fn new(on_click: OnClick) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { on_click });
        // SAFETY: `NSObject`'s `init`, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

/// `UNUserNotificationCenter.currentNotificationCenter`, asked for anew on each call, so the type
/// is `Send`. Only made inside an `.app` bundle.
#[derive(Debug)]
pub struct NotificationCenter;

fn center() -> Retained<UNUserNotificationCenter> {
    UNUserNotificationCenter::currentNotificationCenter()
}

fn strings(ids: &[String]) -> Retained<NSArray<NSString>> {
    let ids: Vec<Retained<NSString>> = ids.iter().map(|id| NSString::from_str(id)).collect();
    NSArray::from_retained_slice(&ids)
}

/// A callback to call once from a block macOS may call from any thread.
fn once<T: 'static>(then: Box<dyn FnOnce(T) + Send>) -> impl Fn(T) + 'static {
    let then = Mutex::new(Some(then));
    move |value| {
        if let Some(then) = then.lock().unwrap_or_else(PoisonError::into_inner).take() {
            then(value);
        }
    }
}

impl NotificationCenter {
    /// Sets the delegate, which calls `on_click` with a clicked notification's session. Call it
    /// while the app launches.
    pub fn install(on_click: impl Fn(SessionKey) + Send + Sync + 'static) -> Self {
        let delegate = Delegate::new(Box::new(on_click));
        center().setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center keeps its delegate weakly: this one lives as long as the process.
        std::mem::forget(delegate);
        Self
    }
}

impl Center for NotificationCenter {
    fn post(&self, notice: &Notice) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        if let Some(subtitle) = &notice.subtitle {
            content.setSubtitle(&NSString::from_str(subtitle));
        }
        content.setBody(&NSString::from_str(&notice.body));
        content.setThreadIdentifier(&NSString::from_str(&notice.thread));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&notice.id),
            &content,
            None,
        );
        let id = notice.id.clone();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: macOS passes a valid `NSError` or null.
            if let Some(error) = unsafe { error.as_ref() } {
                tracing::warn!(%id, error = %crate::macos::describe(error), "could not post a notification");
            }
        });
        center().addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }

    fn withdraw(&self, ids: &[String]) {
        let ids = strings(ids);
        let center = center();
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
    }

    fn delivered(&self, then: Box<dyn FnOnce(Vec<String>) + Send>) {
        let then = once(then);
        let block = RcBlock::new(move |notifications: NonNull<NSArray<UNNotification>>| {
            // SAFETY: macOS passes a valid array for the call.
            let notifications = unsafe { notifications.as_ref() };
            then(
                notifications
                    .iter()
                    .map(|notification| notification.request().identifier().to_string())
                    .collect(),
            );
        });
        center().getDeliveredNotificationsWithCompletionHandler(&block);
    }

    fn permission(&self, then: Box<dyn FnOnce(NotificationPermission) + Send>) {
        let then = once(then);
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: macOS passes valid settings for the call.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            then(permission_of(status));
        });
        center().getNotificationSettingsWithCompletionHandler(&block);
    }

    fn request(&self, then: Box<dyn FnOnce(Option<String>) + Send>) {
        let then = once(then);
        let block = RcBlock::new(move |_granted: Bool, error: *mut NSError| {
            // SAFETY: macOS passes a valid `NSError` or null.
            then(unsafe { error.as_ref() }.map(crate::macos::describe));
        });
        center().requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &block,
        );
    }

    fn open_settings(&self) {
        // System Settings › Notifications, on Nakama's own page when macOS knows the app.
        let mut url =
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension".to_owned();
        if let Some(bundle) = NSBundle::mainBundle().bundleIdentifier() {
            url.push_str("?id=");
            url.push_str(&bundle.to_string());
        }
        // `open` returns at once; waited for off the calling thread, so it leaves no zombie.
        std::thread::spawn(move || {
            if let Err(error) = std::process::Command::new("/usr/bin/open")
                .arg(&url)
                .status()
            {
                tracing::warn!(%error, "could not open System Settings › Notifications");
            }
        });
    }
}

/// What macOS's authorization status means for Settings.
fn permission_of(status: UNAuthorizationStatus) -> NotificationPermission {
    match status {
        UNAuthorizationStatus::Denied => NotificationPermission::Denied,
        UNAuthorizationStatus::Authorized
        | UNAuthorizationStatus::Provisional
        | UNAuthorizationStatus::Ephemeral => NotificationPermission::Allowed,
        _ => NotificationPermission::NotDetermined,
    }
}
