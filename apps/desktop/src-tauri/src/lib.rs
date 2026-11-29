//! The Nakama desktop app: the Tauri shell, the typed commands the webview calls, and the ingest
//! server that receives agent events.

mod commands;
mod ingest;

use tauri::Manager;
use tauri_specta::{Builder, collect_commands};

/// The tauri-specta builder holding every typed command.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![commands::app_info::<tauri::Wry>])
}

/// Starts the app, or returns at once if another Nakama is already running.
///
/// # Panics
///
/// Panics if Tauri fails to start the app.
pub fn run() {
    // Log lines go to stderr for now; log files in the support directory (PRD 03 FR-4a) come
    // later. An error means a subscriber is already set, which is fine.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .try_init();

    // Before any window exists, so a second instance exits without showing anything.
    let server = match ingest::bind(ingest::config()) {
        ingest::Startup::Bound(server) => Some(server),
        ingest::Startup::AlreadyRunning => return,
        ingest::Startup::Unavailable => None,
    };

    let builder = specta_builder();
    let app = tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);
            if let Some(server) = server {
                app.manage(ingest::start(server));
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building the Nakama app");
    app.run(|app, event| {
        // Commit every batch already received before the process ends.
        if let tauri::RunEvent::Exit = event
            && let Some(ingest) = app.try_state::<ingest::Running>()
        {
            ingest.stop();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use specta_typescript::Typescript;

    use super::*;

    /// Where the generated TypeScript bindings live, relative to this crate's manifest.
    const BINDINGS_PATH: &str = "../src/bindings.ts";

    /// Fails when `apps/desktop/src/bindings.ts` no longer matches the commands. Run
    /// `pnpm codegen` to rewrite it.
    #[test]
    fn committed_bindings_are_up_to_date() {
        let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join(BINDINGS_PATH);
        // Only `NAKAMA_UPDATE_BINDINGS=1` writes, and never in CI, where the file is checked.
        let update = std::env::var_os("NAKAMA_UPDATE_BINDINGS").is_some_and(|value| value == "1");
        assert!(
            !update || std::env::var_os("CI").is_none(),
            "NAKAMA_UPDATE_BINDINGS=1 is set in CI: it would rewrite the bindings instead of \
             checking them"
        );
        if update {
            specta_builder()
                .export(Typescript::default(), &committed)
                .expect("failed to write the bindings");
            return;
        }

        let dir = std::env::temp_dir().join(format!("nakama-bindings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fresh = dir.join("bindings.ts");
        specta_builder()
            .export(Typescript::default(), &fresh)
            .expect("failed to export the bindings");
        let fresh = std::fs::read_to_string(&fresh).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let committed = std::fs::read_to_string(&committed).unwrap_or_default();
        assert!(
            fresh == committed,
            "apps/desktop/src/bindings.ts is stale: run `pnpm codegen` and commit the result"
        );
    }
}
