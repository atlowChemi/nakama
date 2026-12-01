//! Start at login (PRD 06 FR-3): Nakama as its own login item, through `SMAppService.mainApp`
//! (SHL-P1; `tauri-plugin-autostart` only offers a launch agent or an `AppleScript`
//! one).
//!
//! The commands here are what Settings' toggle (INS-7) calls: [`login_item_status`] reads what
//! macOS reports, [`login_item_register`] and [`login_item_unregister`] change it, and
//! [`login_item_open_settings`] opens System Settings › General › Login Items & Extensions, where
//! the user approves an item that requires it.
//!
//! - **Off by default for now.** FR-3 turns it on at the end of onboarding, which is M5. Until
//!   then nothing registers the login item on its own: it is on only once something calls
//!   [`login_item_register`].
//! - **`notFound` is off.** macOS reports `notFound` before the app was ever registered, and
//!   `unregister` then fails with "Operation not permitted" (SHL-P1), so unregistering a login
//!   item that is not registered does nothing.
//! - **Needs the app bundle.** Outside an `.app` bundle (`pnpm tauri dev`) the login item is
//!   [`LoginItemState::Unavailable`] and the changes are refused with a note; check it with
//!   `pnpm tauri build --debug --bundles app`.
//! - **A login launch** shows only the menu bar item (Q42): see [`crate::window`].

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::{State, async_runtime};

/// What `SMAppService.status` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    /// Not registered, or unregistered since.
    NotRegistered,
    /// Registered and allowed: macOS opens the app at login.
    Enabled,
    /// Registered, but the user has to allow it in System Settings first.
    RequiresApproval,
    /// macOS does not know the service: the app was never registered, or it does not run from a
    /// bundle.
    NotFound,
    /// A status this build does not know.
    Unknown(isize),
}

/// The login item service: `SMAppService.mainApp` in the app ([`crate::macos::MainAppService`]),
/// a fake in tests.
pub trait Service: Send + Sync {
    /// The service's status.
    fn status(&self) -> ServiceStatus;
    /// Registers the app as a login item.
    ///
    /// # Errors
    ///
    /// macOS's reason, in words.
    fn register(&self) -> Result<(), String>;
    /// Unregisters it.
    ///
    /// # Errors
    ///
    /// macOS's reason, in words.
    fn unregister(&self) -> Result<(), String>;
    /// Opens System Settings › General › Login Items & Extensions.
    fn open_settings(&self);
}

/// Whether Nakama opens at login, for Settings' toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LoginItemState {
    /// On: macOS opens Nakama at login.
    Enabled,
    /// On, but the user has to allow it in System Settings › General › Login Items & Extensions
    /// first ([`login_item_open_settings`]). The toggle shows on, with that note.
    RequiresApproval,
    /// Off.
    Disabled,
    /// This build cannot be a login item: it does not run from an `.app` bundle. The toggle is
    /// disabled, with the note.
    Unavailable,
}

/// The login item's state, with a sentence to show next to the toggle when there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LoginItemStatus {
    /// The state.
    pub state: LoginItemState,
    /// What the user should know: why it is unavailable, or that it needs their approval.
    pub note: Option<String>,
}

/// Why changing the login item failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoginItemError {
    /// This build cannot be a login item (see [`LoginItemState::Unavailable`]).
    Unavailable {
        /// Why.
        message: String,
    },
    /// macOS refused the change.
    Failed {
        /// macOS's reason.
        message: String,
    },
}

/// The note for a build outside an `.app` bundle.
pub const UNAVAILABLE_NOTE: &str = "Start at login works only in the app bundle. This build runs \
                                    as a bare executable (pnpm tauri dev); build one with pnpm \
                                    tauri build --debug --bundles app.";

/// The note while macOS waits for the user's approval.
pub const APPROVAL_NOTE: &str =
    "Allow Nakama in System Settings › General › Login Items & Extensions.";

/// Whether `bundle_path` (the main bundle's path) is an `.app` bundle. A bare executable's bundle
/// is the folder it runs from, such as `target/debug`.
#[must_use]
pub fn is_app_bundle(bundle_path: &std::path::Path) -> bool {
    bundle_path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

/// The login item, kept in Tauri's state. Holds no service outside an `.app` bundle.
#[derive(Clone)]
pub struct LoginItem(Option<Arc<dyn Service>>);

impl std::fmt::Debug for LoginItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LoginItem")
            .field(&self.0.as_ref().map(|_| "service"))
            .finish()
    }
}

impl LoginItem {
    /// `SMAppService.mainApp` when the app runs from an `.app` bundle; unavailable otherwise.
    #[must_use]
    pub fn for_this_app() -> Self {
        #[cfg(target_os = "macos")]
        if crate::macos::in_app_bundle() {
            return Self::with(Arc::new(crate::macos::MainAppService));
        }
        Self::unavailable()
    }

    /// A login item backed by `service`.
    #[must_use]
    pub fn with(service: Arc<dyn Service>) -> Self {
        Self(Some(service))
    }

    /// A build that cannot be a login item.
    #[must_use]
    pub fn unavailable() -> Self {
        Self(None)
    }

    fn service(&self) -> Result<&Arc<dyn Service>, LoginItemError> {
        self.0.as_ref().ok_or_else(|| LoginItemError::Unavailable {
            message: UNAVAILABLE_NOTE.to_owned(),
        })
    }

    /// What macOS reports now.
    #[must_use]
    pub fn status(&self) -> LoginItemStatus {
        let Some(service) = &self.0 else {
            return LoginItemStatus {
                state: LoginItemState::Unavailable,
                note: Some(UNAVAILABLE_NOTE.to_owned()),
            };
        };
        status_of(service.status())
    }

    /// Turns it on. Does nothing when it already is (enabled, or waiting for approval).
    ///
    /// # Errors
    ///
    /// [`LoginItemError::Unavailable`] outside a bundle; [`LoginItemError::Failed`] when macOS
    /// refuses.
    pub fn register(&self) -> Result<LoginItemStatus, LoginItemError> {
        let service = self.service()?;
        if !matches!(
            service.status(),
            ServiceStatus::Enabled | ServiceStatus::RequiresApproval
        ) {
            service
                .register()
                .map_err(|message| LoginItemError::Failed { message })?;
        }
        Ok(status_of(service.status()))
    }

    /// Turns it off. Does nothing when it is not registered: `unregister` fails while the status
    /// is `notFound` (SHL-P1).
    ///
    /// # Errors
    ///
    /// As [`Self::register`].
    pub fn unregister(&self) -> Result<LoginItemStatus, LoginItemError> {
        let service = self.service()?;
        if matches!(
            service.status(),
            ServiceStatus::Enabled | ServiceStatus::RequiresApproval
        ) {
            service
                .unregister()
                .map_err(|message| LoginItemError::Failed { message })?;
        }
        Ok(status_of(service.status()))
    }

    /// Opens System Settings › General › Login Items & Extensions.
    ///
    /// # Errors
    ///
    /// [`LoginItemError::Unavailable`] outside a bundle.
    pub fn open_settings(&self) -> Result<(), LoginItemError> {
        self.service()?.open_settings();
        Ok(())
    }
}

fn status_of(status: ServiceStatus) -> LoginItemStatus {
    match status {
        ServiceStatus::Enabled => LoginItemStatus {
            state: LoginItemState::Enabled,
            note: None,
        },
        ServiceStatus::RequiresApproval => LoginItemStatus {
            state: LoginItemState::RequiresApproval,
            note: Some(APPROVAL_NOTE.to_owned()),
        },
        ServiceStatus::NotRegistered | ServiceStatus::NotFound => LoginItemStatus {
            state: LoginItemState::Disabled,
            note: None,
        },
        ServiceStatus::Unknown(code) => {
            tracing::warn!(
                code,
                "SMAppService reported a status this build does not know"
            );
            LoginItemStatus {
                state: LoginItemState::Disabled,
                note: None,
            }
        }
    }
}

/// Runs `call` on Tauri's blocking pool: `SMAppService` talks to a system daemon.
async fn blocking<T: Send + 'static>(
    login_item: &LoginItem,
    call: impl FnOnce(&LoginItem) -> Result<T, LoginItemError> + Send + 'static,
) -> Result<T, LoginItemError> {
    let login_item = login_item.clone();
    async_runtime::spawn_blocking(move || call(&login_item))
        .await
        .map_err(|error| LoginItemError::Failed {
            message: format!("the call failed: {error}"),
        })?
}

/// Whether Nakama opens at login, as macOS reports it.
#[tauri::command]
#[specta::specta]
pub async fn login_item_status(
    login_item: State<'_, LoginItem>,
) -> Result<LoginItemStatus, LoginItemError> {
    blocking(&login_item, |login_item| Ok(login_item.status())).await
}

/// Turns start at login on, and returns the state after. Rejects with a `LoginItemError` outside
/// the app bundle or when macOS refuses. The state may be `requires_approval`: the user then
/// allows Nakama in System Settings (`login_item_open_settings`).
#[tauri::command]
#[specta::specta]
pub async fn login_item_register(
    login_item: State<'_, LoginItem>,
) -> Result<LoginItemStatus, LoginItemError> {
    blocking(&login_item, LoginItem::register).await
}

/// Turns start at login off, and returns the state after. Does nothing when it is already off.
/// Rejects with a `LoginItemError` outside the app bundle or when macOS refuses.
#[tauri::command]
#[specta::specta]
pub async fn login_item_unregister(
    login_item: State<'_, LoginItem>,
) -> Result<LoginItemStatus, LoginItemError> {
    blocking(&login_item, LoginItem::unregister).await
}

/// Opens System Settings › General › Login Items & Extensions. Rejects with a `LoginItemError`
/// outside the app bundle.
#[tauri::command]
#[specta::specta]
pub async fn login_item_open_settings(
    login_item: State<'_, LoginItem>,
) -> Result<(), LoginItemError> {
    blocking(&login_item, LoginItem::open_settings).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// A login item service that records the calls it gets and follows macOS's rules: register
    /// enables (or waits for approval), unregister fails unless registered.
    struct Fake {
        status: Mutex<ServiceStatus>,
        needs_approval: bool,
        calls: Mutex<Vec<&'static str>>,
    }

    impl Fake {
        fn new(status: ServiceStatus) -> Arc<Self> {
            Arc::new(Self {
                status: Mutex::new(status),
                needs_approval: false,
                calls: Mutex::default(),
            })
        }

        fn needing_approval() -> Arc<Self> {
            Arc::new(Self {
                status: Mutex::new(ServiceStatus::NotFound),
                needs_approval: true,
                calls: Mutex::default(),
            })
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Service for Fake {
        fn status(&self) -> ServiceStatus {
            *self.status.lock().unwrap()
        }

        fn register(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("register");
            *self.status.lock().unwrap() = if self.needs_approval {
                ServiceStatus::RequiresApproval
            } else {
                ServiceStatus::Enabled
            };
            Ok(())
        }

        fn unregister(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("unregister");
            let mut status = self.status.lock().unwrap();
            if matches!(
                *status,
                ServiceStatus::NotFound | ServiceStatus::NotRegistered
            ) {
                return Err("Operation not permitted (SMAppServiceErrorDomain 1)".to_owned());
            }
            *status = ServiceStatus::NotRegistered;
            Ok(())
        }

        fn open_settings(&self) {
            self.calls.lock().unwrap().push("open_settings");
        }
    }

    fn state(status: ServiceStatus) -> LoginItemState {
        LoginItem::with(Fake::new(status)).status().state
    }

    #[test]
    fn only_an_app_bundle_can_be_a_login_item() {
        use std::path::Path;

        assert!(is_app_bundle(Path::new("/Applications/Nakama.app")));
        assert!(is_app_bundle(Path::new(
            "/Users/someone/Applications/Nakama.APP"
        )));
        assert!(!is_app_bundle(Path::new("/work/nakama/target/debug")));
        assert!(!is_app_bundle(Path::new(
            "/work/nakama/target/debug/nakama-desktop"
        )));
        assert!(!is_app_bundle(Path::new("/work/app")));
        assert!(!is_app_bundle(Path::new("")));
    }

    #[test]
    fn not_found_and_not_registered_are_off() {
        assert_eq!(state(ServiceStatus::NotFound), LoginItemState::Disabled);
        assert_eq!(
            state(ServiceStatus::NotRegistered),
            LoginItemState::Disabled
        );
        assert_eq!(state(ServiceStatus::Unknown(7)), LoginItemState::Disabled);
        assert_eq!(state(ServiceStatus::Enabled), LoginItemState::Enabled);
    }

    #[test]
    fn requires_approval_is_on_with_a_note() {
        let status = LoginItem::with(Fake::new(ServiceStatus::RequiresApproval)).status();
        assert_eq!(status.state, LoginItemState::RequiresApproval);
        assert_eq!(status.note.as_deref(), Some(APPROVAL_NOTE));
    }

    #[test]
    fn register_turns_it_on_once() {
        let fake = Fake::new(ServiceStatus::NotFound);
        let login_item = LoginItem::with(fake.clone());

        assert_eq!(
            login_item.register().unwrap().state,
            LoginItemState::Enabled
        );
        assert_eq!(
            login_item.register().unwrap().state,
            LoginItemState::Enabled
        );
        assert_eq!(fake.calls(), ["register"]);
    }

    #[test]
    fn register_may_leave_it_waiting_for_approval() {
        let fake = Fake::needing_approval();
        let login_item = LoginItem::with(fake.clone());

        let status = login_item.register().unwrap();
        assert_eq!(status.state, LoginItemState::RequiresApproval);
        // Registering again does not help; the user approves in System Settings.
        login_item.register().unwrap();
        login_item.open_settings().unwrap();
        assert_eq!(fake.calls(), ["register", "open_settings"]);
    }

    #[test]
    fn unregister_never_calls_macos_while_not_found() {
        for status in [ServiceStatus::NotFound, ServiceStatus::NotRegistered] {
            let fake = Fake::new(status);
            let login_item = LoginItem::with(fake.clone());

            assert_eq!(
                login_item.unregister().unwrap().state,
                LoginItemState::Disabled
            );
            assert!(fake.calls().is_empty(), "{status:?}");
        }
    }

    #[test]
    fn unregister_turns_it_off() {
        for status in [ServiceStatus::Enabled, ServiceStatus::RequiresApproval] {
            let fake = Fake::new(status);
            let login_item = LoginItem::with(fake.clone());

            assert_eq!(
                login_item.unregister().unwrap().state,
                LoginItemState::Disabled
            );
            assert_eq!(fake.calls(), ["unregister"], "{status:?}");
        }
    }

    #[test]
    fn a_refusal_is_reported() {
        struct Refusing;
        impl Service for Refusing {
            fn status(&self) -> ServiceStatus {
                ServiceStatus::NotRegistered
            }
            fn register(&self) -> Result<(), String> {
                Err("no".to_owned())
            }
            fn unregister(&self) -> Result<(), String> {
                Err("no".to_owned())
            }
            fn open_settings(&self) {}
        }

        assert_eq!(
            LoginItem::with(Arc::new(Refusing)).register(),
            Err(LoginItemError::Failed {
                message: "no".to_owned()
            })
        );
    }

    #[test]
    fn outside_a_bundle_it_is_unavailable_with_a_note() {
        let login_item = LoginItem::unavailable();

        let status = login_item.status();
        assert_eq!(status.state, LoginItemState::Unavailable);
        assert_eq!(status.note.as_deref(), Some(UNAVAILABLE_NOTE));
        let refused = Err(LoginItemError::Unavailable {
            message: UNAVAILABLE_NOTE.to_owned(),
        });
        assert_eq!(login_item.register(), refused);
        assert_eq!(login_item.unregister(), refused);
        assert_eq!(
            login_item.open_settings(),
            Err(LoginItemError::Unavailable {
                message: UNAVAILABLE_NOTE.to_owned()
            })
        );
    }
}
