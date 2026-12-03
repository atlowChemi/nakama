//! Links in agents' messages (ADR 0003, CNV-3): the webview never navigates. A click emits the URL,
//! the webview calls `open_link`, and the URL opens in the app macOS chooses for it (the browser,
//! the mail app) through `NSWorkspace`. The command checks the scheme again: only `http`, `https`
//! and `mailto`. Every webview also refuses to navigate anywhere outside the app's own pages
//! ([`navigation_guard`]), so a link that escapes the click handler cannot replace the app.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Runtime, State, Url, async_runtime};

/// How long the command waits for the main thread to hand the URL over.
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(5);

/// The schemes a link may open.
const SCHEMES: [&str; 3] = ["http", "https", "mailto"];

type Open = dyn Fn(Url) -> Result<(), String> + Send + Sync;

/// What opens a URL outside the app. Kept in Tauri's state.
#[derive(Clone)]
pub struct Opener(Arc<Open>);

impl std::fmt::Debug for Opener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Opener").finish_non_exhaustive()
    }
}

impl Opener {
    /// Opens URLs through `open`.
    pub fn new(open: impl Fn(Url) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(open))
    }

    /// The app's own: `NSWorkspace`'s `openURL:` on the main thread. Elsewhere than macOS, it
    /// always fails.
    pub fn for_this_app<R: Runtime>(app: &AppHandle<R>) -> Self {
        let app = app.clone();
        Self::new(move |url| {
            let (done, result) = std::sync::mpsc::channel();
            app.run_on_main_thread(move || {
                let _ = done.send(open_on_main_thread(&url));
            })
            .map_err(|error| error.to_string())?;
            result
                .recv_timeout(MAIN_THREAD_WAIT)
                .map_err(|_| "the main thread did not answer".to_owned())?
        })
    }
}

#[cfg(target_os = "macos")]
fn open_on_main_thread(url: &Url) -> Result<(), String> {
    let main_thread =
        objc2::MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_owned())?;
    if crate::macos::open_url(main_thread, url.as_str()) {
        Ok(())
    } else {
        Err("no app opened the link".to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
fn open_on_main_thread(_url: &Url) -> Result<(), String> {
    Err("links open only on macOS".to_owned())
}

/// Why a link was not opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenLinkError {
    /// Not an absolute `http`, `https` or `mailto` URL.
    NotAllowed,
    /// macOS could not open it.
    Failed {
        /// What went wrong.
        message: String,
    },
}

/// `url` when a link may open it: an absolute `http`, `https` or `mailto` URL.
pub(crate) fn allowed_link(url: &str) -> Option<Url> {
    let parsed = Url::parse(url).ok()?;
    SCHEMES.contains(&parsed.scheme()).then_some(parsed)
}

/// Opens a link from a message outside the app (ADR 0003): only an absolute `http`, `https` or
/// `mailto` URL, in the app macOS chooses for it. Rejects with an `OpenLinkError` otherwise.
#[tauri::command]
#[specta::specta]
pub async fn open_link(opener: State<'_, Opener>, url: String) -> Result<(), OpenLinkError> {
    let url = allowed_link(&url).ok_or(OpenLinkError::NotAllowed)?;
    let opener = opener.inner().clone();
    async_runtime::spawn_blocking(move || (opener.0)(url))
        .await
        .map_err(|error| OpenLinkError::Failed {
            message: error.to_string(),
        })?
        .map_err(|message| OpenLinkError::Failed { message })
}

/// Whether a webview may navigate to `url`: only the app's own pages, served from `tauri://`
/// in a built app, or from `dev` (the dev server) in a debug run.
pub(crate) fn may_navigate(url: &Url, dev: Option<&Url>) -> bool {
    let own = url.scheme() == "tauri" && url.host_str() == Some("localhost");
    let served = dev.is_some_and(|dev| dev.origin() == url.origin());
    own || served
}

/// A plugin that keeps every webview on the app's own pages (ADR 0003's navigation guard).
pub fn navigation_guard<R: Runtime>(dev: Option<Url>) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("navigation-guard")
        .on_navigation(move |_webview, url| {
            let allowed = may_navigate(url, dev.as_ref());
            if !allowed {
                tracing::warn!(
                    scheme = url.scheme(),
                    "refused a navigation away from the app"
                );
            }
            allowed
        })
        .build()
}

#[cfg(test)]
mod tests {
    use tauri::Manager;
    use tauri::test::mock_app;

    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn only_web_and_mail_links_open() {
        for allowed in [
            "https://example.com/a",
            "http://example.com",
            "mailto:ops@example.com",
        ] {
            assert!(allowed_link(allowed).is_some(), "{allowed}");
        }
        for refused in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "tauri://localhost/",
            "/relative",
            "//host/x",
            "ftp://example.com",
            "",
        ] {
            assert!(allowed_link(refused).is_none(), "{refused}");
        }
    }

    #[test]
    fn the_command_opens_an_allowed_link_and_refuses_the_rest() {
        let app = mock_app();
        let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = Arc::clone(&opened);
        app.manage(Opener::new(move |url| {
            recorded.lock().unwrap().push(url.to_string());
            Ok(())
        }));
        let open = |url: &str| async_runtime::block_on(open_link(app.state(), url.to_owned()));

        assert_eq!(open("https://example.com/docs"), Ok(()));
        assert_eq!(open("javascript:alert(1)"), Err(OpenLinkError::NotAllowed));
        assert_eq!(open("file:///etc/passwd"), Err(OpenLinkError::NotAllowed));
        assert_eq!(*opened.lock().unwrap(), ["https://example.com/docs"]);
    }

    #[test]
    fn a_failure_to_open_is_reported() {
        let app = mock_app();
        app.manage(Opener::new(|_| Err("no browser".to_owned())));
        assert_eq!(
            async_runtime::block_on(open_link(app.state(), "https://example.com".to_owned())),
            Err(OpenLinkError::Failed {
                message: "no browser".to_owned()
            })
        );
    }

    #[test]
    fn webviews_stay_on_the_app_pages() {
        let dev = url("http://localhost:1420");
        assert!(may_navigate(&url("tauri://localhost/"), None));
        assert!(may_navigate(&url("tauri://localhost/popover.html"), None));
        assert!(may_navigate(
            &url("http://localhost:1420/#/agents"),
            Some(&dev)
        ));
        assert!(!may_navigate(&url("http://localhost:1420/"), None));
        assert!(!may_navigate(&url("https://example.com/"), Some(&dev)));
        assert!(!may_navigate(&url("http://localhost:1421/"), Some(&dev)));
        assert!(!may_navigate(&url("tauri://evil.example.com/"), None));
        assert!(!may_navigate(&url("file:///etc/passwd"), Some(&dev)));
    }
}
