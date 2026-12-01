//! The Nakama desktop app: the Tauri shell, the typed commands the webview calls, and the ingest
//! server that receives agent events.

mod commands;
mod ignore;
mod ingest;
mod installer;
mod sessions;

use tauri::Manager;
use tauri_specta::{Builder, Event, collect_commands, collect_events};

/// The tauri-specta builder holding every typed command and event.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // One TypeScript type per Rust type, as `@nakama/schema-ts` has, instead of a
        // `_Serialize` and a `_Deserialize` variant of every type with an optional field.
        .disable_serde_phases()
        .commands(collect_commands![
            commands::app_info::<tauri::Wry>,
            sessions::list_sessions,
            sessions::get_session,
            ignore::get_ignore_list,
            ignore::set_ignore_list,
            installer::installer_status,
            installer::installer_preview,
            installer::installer_confirm::<tauri::Wry>,
            installer::installer_cancel,
        ])
        .events(collect_events![
            sessions::SessionsChanged,
            sessions::SessionsRemoved,
            installer::ConnectionChanged,
            installer::ConnectionMenuPicked,
        ])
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
    let config = ingest::config();
    let database_path = config.as_ref().map(|config| config.database_path.clone());
    let server = match ingest::bind(config) {
        ingest::Startup::Bound(server) => Some(server),
        ingest::Startup::AlreadyRunning => return,
        ingest::Startup::Unavailable => None,
    };
    // The ignore list (PRD 03 FR-18), next to the database, shared by the store and the bridge.
    let ignore = std::sync::Arc::new(database_path.as_ref().map_or_else(
        nakama_core::ignore::Ignore::default,
        |path| {
            nakama_core::ignore::Ignore::load(
                path.with_file_name(nakama_core::ignore::IGNORE_FILE),
                std::env::home_dir(),
            )
        },
    ));
    // The store drops ignored sessions' events, and retention ends the stored ones it hides.
    let server = server.map(|server| server.with_ignore(std::sync::Arc::clone(&ignore)));

    let builder = specta_builder();
    let app = tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            // Events first: emitting one that is not mounted panics.
            builder.mount_events(app);
            let installer = installer::Installer::from_env().map(std::sync::Arc::new);
            // Temporary M1 entry points (until SHL-2 and INS-7a): the app menu's Connect or
            // Disconnect item. It shows Connect until the launch check reports the state.
            if let Err(error) =
                installer::menu::install(app.handle(), installer::ConnectionState::NotConnected)
            {
                tracing::warn!(%error, "could not set the app menu");
            }
            // Verify and repair on launch (INS-4), off the main thread: startup never waits.
            if let Some(installer) = &installer {
                let handle = app.handle().clone();
                let check = installer::spawn_launch_check(std::sync::Arc::clone(installer), move |status| {
                    installer::announce(&handle, status);
                });
                if let Err(error) = check {
                    // Without its thread, read the state here once (no repair), so the menu does
                    // not stay on Connect.
                    tracing::warn!(%error, "could not start the installer's launch check");
                    installer::menu::update(app.handle(), installer.status().state);
                }
            }
            app.manage(installer::InstallerState(installer));
            if let (Some(server), Some(database_path)) = (server, database_path) {
                // The server has opened the database and brought it up to date.
                // Resolves project folders (git repositories and worktrees) on threads of their own,
                // for the commands and the change events alike, and keeps their answers next to
                // the database (opened on first use, on those threads), so a folder deleted since
                // keeps its card.
                let memory = std::sync::Arc::new(nakama_core::store::FolderMemory::at(
                    database_path.with_file_name(nakama_core::store::FOLDERS_FILE),
                ));
                let worktrees = std::sync::Arc::new(
                    nakama_core::worktree::Worktrees::start_remembering(std::sync::Arc::clone(
                        &memory,
                    )),
                );
                // Where Desktop sessions were placed, read once here (one small table).
                let places = sessions::Places::remembering(worktrees, memory);
                let reader =
                    sessions::SessionReader::open_with(&database_path, std::sync::Arc::new(places))
                        .with_ignore(ignore);
                let handle = app.handle().clone();
                let removed_handle = app.handle().clone();
                let (on_change, on_removed) = sessions::changes(
                    &reader,
                    move |changed: sessions::SessionsChanged| {
                        if let Err(error) = changed.emit(&handle) {
                            tracing::warn!(%error, "could not send sessions_changed to the webview");
                        }
                    },
                    move |removed: sessions::SessionsRemoved| {
                        if let Err(error) = removed.emit(&removed_handle) {
                            tracing::warn!(%error, "could not send sessions_removed to the webview");
                        }
                    },
                );
                app.manage(reader);
                app.manage(ingest::start(server, on_change, on_removed));
            } else {
                app.manage(sessions::SessionReader::unavailable());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building the Nakama app");
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            // Commit every batch already received before the process ends.
            if let Some(ingest) = app.try_state::<ingest::Running>() {
                ingest.stop();
            }
            // Then let the change events emit what is left, and save the placements queued by
            // then, waiting a bounded time: a disk that does not answer never holds the exit up
            // for long. (Folder answers are saved as they are found; see `finish`.)
            if let Some(reader) = app.try_state::<sessions::SessionReader>()
                && !reader.finish(sessions::SAVE_WAIT_AT_EXIT)
            {
                tracing::warn!("some placements were not saved before exit");
            }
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
