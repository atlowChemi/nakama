//! The Nakama desktop app: the Tauri shell, the typed commands the webview calls, and the ingest
//! server that receives agent events.

mod answers;
mod commands;
mod conversation;
mod decisions;
mod destination;
mod ignore;
mod ingest;
mod installer;
mod links;
mod login_item;
#[cfg(target_os = "macos")]
mod macos;
mod messages;
mod notify;
mod pins;
mod popover;
mod reveal;
mod sessions;
mod tray;
mod window;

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
            sessions::mark_session_read,
            reveal::reveal_transcript,
            conversation::open_conversation::<tauri::Wry>,
            conversation::close_conversation::<tauri::Wry>,
            conversation::conversation_image::<tauri::Wry>,
            links::open_link,
            ignore::get_ignore_list,
            ignore::set_ignore_list,
            pins::list_pinned_projects,
            pins::pin_project,
            pins::unpin_project,
            installer::installer_status,
            installer::installer_preview,
            installer::installer_confirm::<tauri::Wry>,
            installer::installer_cancel,
            login_item::login_item_status,
            login_item::login_item_register,
            login_item::login_item_unregister,
            login_item::login_item_open_settings,
            notify::notifications_status,
            notify::notifications_request,
            notify::notifications_open_settings,
            destination::take_destination,
            popover::popover_close::<tauri::Wry>,
            popover::popover_open::<tauri::Wry>,
            popover::popover_quit::<tauri::Wry>,
            popover::popover_resize::<tauri::Wry>,
            decisions::list_pending_permissions,
            decisions::decide_permission,
            decisions::answer_held_question,
            decisions::answer_held_question_in_words,
            messages::messaging_status,
            messages::send_message,
            messages::sent_messages,
            answers::answer_question::<tauri::Wry>,
            answers::list_answered_questions,
        ])
        .events(collect_events![
            sessions::SessionsChanged,
            sessions::SessionsRemoved,
            installer::ConnectionChanged,
            installer::ConnectionMenuPicked,
            destination::DestinationRequested,
            popover::PopoverShown,
            decisions::PendingPermissionsChanged,
            conversation::ConversationChanged,
            window::MainWindowShown,
            answers::QuestionsAnswered,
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
    // When the last batch arrived, for the installer's "not reporting" check (INS-9). Only for a
    // server that runs (it starts below only with a database): without one, nothing can arrive,
    // so whether sessions report is not checked.
    // Also whether permission prompts are reminded, which the installer sets from each status
    // check: the server answers a prompt with no reminder only then (HKH-9).
    let (activity, reminders) = server
        .as_ref()
        .filter(|_| database_path.is_some())
        .map(|server| (server.activity(), server.reminders()))
        .unzip();

    let builder = specta_builder();
    let context = tauri::generate_context!();
    // The dev server's pages are the app's own in a debug run (ADR 0003's navigation guard).
    let dev_url = tauri::is_dev()
        .then(|| context.config().build.dev_url.clone())
        .flatten();
    let app = tauri::Builder::default()
        .plugin(links::navigation_guard(dev_url))
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            // Events first: emitting one that is not mounted panics.
            builder.mount_events(app);
            let installer = installer::Installer::from_env()
                .map(|installer| match (activity, reminders) {
                    (Some(activity), Some(reminders)) => {
                        installer.with_activity(activity).with_reminders(reminders)
                    }
                    _ => installer,
                })
                .map(std::sync::Arc::new);
            install_shell(app);
            // The launch check (INS-4) and the reporting watch (INS-9), off the main thread.
            if let Some(installer) = &installer {
                installer::start_checks(app.handle(), installer);
            }
            app.manage(installer::InstallerState(installer));
            // Held permission requests (RPL-1): empty, and never answered, without a server.
            let decisions = nakama_core::replies::permission::Decisions::new();
            decisions::emit_changes(app.handle(), &decisions);
            app.manage(decisions.clone());
            app.manage(answers::Answers::default());
            if let (Some(server), Some(database_path)) = (server, database_path) {
                start_sessions(app, server, &database_path, ignore, &decisions);
            } else {
                app.manage(sessions::SessionReader::unavailable());
                app.manage(sessions::SeenSessions::unavailable());
            }
            // The window is created hidden; a login launch leaves it so (Q42).
            window::at_launch(app.handle());
            Ok(())
        })
        // Closing the window hides it.
        .on_window_event(window::on_window_event)
        // A reload closes the conversations the page had open.
        .on_page_load(conversation::on_page_load)
        .build(context)
        .expect("error while building the Nakama app");
    // No Dock icon until the window opens (window.rs). Set here, on the built app, so tao applies
    // it as the app finishes launching; set in `setup()`, the Dock icon would flash first.
    #[cfg(target_os = "macos")]
    let mut app = app;
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    app.run(on_run_event);
}

/// The parts of the app around its window: where the popover opens the window (FR-11), the
/// popover (SHL-5), the menu bar item (SHL-3), notifications (SHL-4), the login item and the app
/// menu.
fn install_shell(app: &tauri::App) {
    // The popover and its destinations before the menu bar item that opens it.
    app.manage(destination::Pending::default());
    popover::install(app.handle());
    // The menu bar item, before the installer's menus: they update its menu too.
    if let Err(error) = tray::install(app.handle(), installer::ConnectionState::NotConnected) {
        tracing::warn!(%error, "could not add the menu bar item");
    }
    // Notifications (SHL-4): the delegate is set here, while the app launches, so a click that
    // launched Nakama is delivered.
    notify::install(app.handle());
    // Reveal transcript in Finder (PRD 08 FR-10).
    app.manage(reveal::Finder::for_this_app(app.handle()));
    // Messages Nakama sends (RPL-4), recorded so conversations mark them "Sent from Nakama".
    let outbox = std::sync::Arc::new(nakama_core::replies::outbox::Outbox::new());
    app.manage(messages::Messages::new(std::sync::Arc::clone(&outbox)));
    // Conversations (CNV-3): read without a database too, which then refuses every open.
    app.manage(conversation::Conversations::for_this_app(
        app.handle(),
        outbox,
    ));
    // Links in messages open outside the app (ADR 0003).
    app.manage(links::Opener::for_this_app(app.handle()));
    // Start at login (PRD 06 FR-3): off until onboarding (M5) turns it on.
    app.manage(login_item::LoginItem::for_this_app());
    // Temporary M1 entry points (until SHL-2 and INS-7a): the app menu's Connect or Disconnect
    // item. It shows Connect until the launch check reports the state.
    if let Err(error) =
        installer::menu::install(app.handle(), installer::ConnectionState::NotConnected)
    {
        tracing::warn!(%error, "could not set the app menu");
    }
}

/// Starts the sessions bridge on a bound ingest server whose database is at `database_path`: the
/// reader the commands use, the change events, the menu bar count, the notifications, where
/// sessions are marked read, the held permission requests (`decisions`, RPL-1), and the server
/// itself.
fn start_sessions(
    app: &tauri::App,
    server: nakama_core::ingest::IngestServer,
    database_path: &std::path::Path,
    ignore: std::sync::Arc<nakama_core::ignore::Ignore>,
    decisions: &nakama_core::replies::permission::Decisions,
) {
    // The server has opened the database and brought it up to date.
    // Resolves project folders (git repositories and worktrees) on threads of their own,
    // for the commands and the change events alike, and keeps their answers next to
    // the database (opened on first use, on those threads), so a folder deleted since
    // keeps its card.
    let memory = std::sync::Arc::new(nakama_core::store::FolderMemory::at(
        database_path.with_file_name(nakama_core::store::FOLDERS_FILE),
    ));
    let worktrees = std::sync::Arc::new(nakama_core::worktree::Worktrees::start_remembering(
        std::sync::Arc::clone(&memory),
    ));
    // Where sessions that joined another folder's repository were placed, read once here (one
    // small table).
    // Never placed by Claude's own folders, or by ignored ones (spec question Q83).
    let places = sessions::Places::remembering(worktrees, memory)
        .passing_over(
            sessions::claude_folders_from_env(),
            Some(std::sync::Arc::clone(&ignore)),
        )
        .following(server.liveness());
    let reader = sessions::SessionReader::open_with(database_path, std::sync::Arc::new(places))
        .with_ignore(ignore);
    let handle = app.handle().clone();
    let removed_handle = app.handle().clone();
    let (mut on_change, mut on_removed) = sessions::changes(
        &reader,
        move |changed| sessions_changed(&handle, &changed),
        move |removed| sessions_removed(&removed_handle, &removed),
    );
    // A held request ends once its session moves on without it, or is deleted.
    let (changed, removed) = (decisions.clone(), decisions.clone());
    let on_change = move |states: Vec<nakama_core::reducer::SessionState>| {
        changed.sessions_changed(&states);
        on_change(states);
    };
    let on_removed = move |keys: Vec<nakama_schema::SessionKey>| {
        removed.sessions_removed(&keys);
        on_removed(keys);
    };
    let server = server.with_responder(decisions.responder());
    // A held request answered here or in the session closes its wait at once (RPL-2, AC-7).
    let writer = server.event_writer();
    decisions.write_resolutions(move |event| {
        if !writer.write(vec![event]) {
            tracing::warn!(
                "could not queue a permission's resolution: the session's next event closes it"
            );
        }
    });
    tray::count_from(app.handle(), reader.clone());
    notify::restore_from(app.handle(), reader.clone());
    app.manage(reader);
    app.manage(sessions::SeenSessions::new(server.seen_writer()));
    app.manage(ingest::start(server, on_change, on_removed));
}

/// Sends a change event to the webview, the menu bar count and the notifications.
fn sessions_changed<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    changed: &sessions::SessionsChanged,
) {
    if let Err(error) = changed.emit(app) {
        tracing::warn!(%error, "could not send sessions_changed to the webview");
    }
    tray::sessions_changed(app, changed);
    notify::sessions_changed(app, changed);
}

/// Sends retention's deletes to the webview, the menu bar count and the notifications.
fn sessions_removed<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    removed: &sessions::SessionsRemoved,
) {
    if let Err(error) = removed.emit(app) {
        tracing::warn!(%error, "could not send sessions_removed to the webview");
    }
    tray::sessions_removed(app, &removed.sessions);
    notify::sessions_removed(app, &removed.sessions);
}

/// What the app does on its run loop's events.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands the run loop's handler an owned event"
)]
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    // A Dock click, or launching Nakama again while it runs (Q42).
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen { .. } = event {
        window::open(app);
    }
    // ⌘Q, the Dock's Quit, logout and the menu bar's Quit all end here (Q41).
    if let tauri::RunEvent::Exit = event {
        // First: the main thread now waits for the change task below, so nothing may queue work
        // for it from there (`tray.rs`).
        tray::stop(app);
        // Held permission requests get `undecided` now, so their helpers print the neutral
        // answer and hang up instead of holding the stop below for its grace (RPL-1).
        if let Some(decisions) = app.try_state::<nakama_core::replies::permission::Decisions>() {
            decisions.end_all();
        }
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
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use specta_typescript::Typescript;

    use super::*;

    /// `Exit` stops the menu bar updates before it waits for the change task; other events do
    /// not. (`Reopen` cannot be built outside Tauri: it is `non_exhaustive`.)
    #[test]
    fn exit_stops_the_menu_bar_updates_first() {
        let app = tauri::test::mock_app();
        tray::manage_for_test(app.handle());

        on_run_event(app.handle(), tauri::RunEvent::Ready);
        assert!(!tray::is_stopped(app.handle()));
        on_run_event(app.handle(), tauri::RunEvent::Exit);
        assert!(tray::is_stopped(app.handle()));
    }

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
