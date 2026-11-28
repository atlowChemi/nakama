//! Typed commands the webview calls. Each one is registered in `crate::specta_builder` and gets a
//! TypeScript binding in `apps/desktop/src/bindings.ts`.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Runtime};

/// The app's name and version, as the bundle reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AppInfo {
    /// The product name, `Nakama`.
    pub name: String,
    /// The app version.
    pub version: String,
}

/// Returns the app's name and version. The sample typed command that proves the bindings.
#[tauri::command]
#[specta::specta]
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands an owned `AppHandle`"
)]
pub fn app_info<R: Runtime>(app: AppHandle<R>) -> AppInfo {
    let package = app.package_info();
    AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use tauri::test::mock_app;

    use super::*;

    #[test]
    fn app_info_reports_the_package_name_and_version() {
        let app = mock_app();
        let package = app.package_info().clone();

        let info = app_info(app.handle().clone());

        assert_eq!(info.name, package.name);
        assert_eq!(info.version, package.version.to_string());
    }
}
