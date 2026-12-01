//! The ignore list's typed commands (PRD 03 FR-18): read it, and replace it with an effect at once.
//!
//! Settings (INS-7b, M5) will edit it on screen. Until then the commands are its whole interface,
//! called from the Web Inspector of a debug build (see `docs/ignore-list.md`), or the list is
//! written to its file before launch.

use std::sync::Arc;

use nakama_core::ignore::{self, Ignore};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri::async_runtime;

use crate::sessions::SessionReader;

/// Sessions to keep out of Nakama: by project folder prefix, or by launching app. Their events
/// are not stored, and they never show anywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct IgnoreList {
    /// Folder prefixes, absolute or starting with `~/`, such as
    /// `~/Library/Application Support/Agent App/agent/`. A session whose project folder or
    /// repository is one of them, or inside one, is ignored.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Launching app names, as sessions show them (`launcher.name`), matched ignoring case.
    #[serde(default)]
    pub launchers: Vec<String>,
}

impl From<ignore::IgnoreList> for IgnoreList {
    fn from(list: ignore::IgnoreList) -> Self {
        Self {
            folders: list.folders,
            launchers: list.launchers,
        }
    }
}

impl From<IgnoreList> for ignore::IgnoreList {
    fn from(list: IgnoreList) -> Self {
        Self {
            folders: list.folders,
            launchers: list.launchers,
        }
    }
}

/// Why the ignore list was not changed. The list in effect is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IgnoreListError {
    /// An entry is not valid: a folder that is not absolute and does not start with `~/`, or one
    /// that would ignore everything (`/`) or the whole home folder (`~`, or a folder above it).
    Invalid {
        /// Which entry, and why.
        message: String,
    },
    /// The list could not be saved.
    Storage {
        /// What went wrong.
        message: String,
    },
}

impl From<ignore::IgnoreError> for IgnoreListError {
    fn from(error: ignore::IgnoreError) -> Self {
        let message = error.to_string();
        match error {
            ignore::IgnoreError::Io(_) => Self::Storage { message },
            ignore::IgnoreError::NotAbsolute(_)
            | ignore::IgnoreError::NoHome(_)
            | ignore::IgnoreError::TooBroad(_) => Self::Invalid { message },
        }
    }
}

/// The ignore list in effect. Empty until the user adds something.
#[tauri::command]
#[specta::specta]
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn get_ignore_list(reader: State<'_, SessionReader>) -> IgnoreList {
    reader.ignore().list().into()
}

/// Replaces the ignore list and saves it. It takes effect at once: the next events of a session it
/// lists are not stored, and every session is sent again in a `sessions_changed` event, ignored
/// ones under `hidden`. Returns the list as saved (entries trimmed, blanks and repeats left out).
/// Rejects with an `IgnoreListError` when an entry is invalid or the list cannot be saved.
#[tauri::command]
#[specta::specta]
pub async fn set_ignore_list(
    reader: State<'_, SessionReader>,
    list: IgnoreList,
) -> Result<IgnoreList, IgnoreListError> {
    let ignore: Arc<Ignore> = Arc::clone(reader.ignore());
    // Resolves each folder's symlinks and writes the file: off the async workers.
    let saved = async_runtime::spawn_blocking(move || ignore.set(&list.into()))
        .await
        .map_err(|error| IgnoreListError::Storage {
            message: format!("saving failed: {error}"),
        })??;
    if let Err(error) = reader.refilter().await {
        // Saved and in effect; only the sessions shown are not refreshed until the next change.
        tracing::warn!(
            ?error,
            "could not send the sessions again after the ignore list changed"
        );
    }
    Ok(saved.into())
}

#[cfg(test)]
mod tests {
    use tauri::Manager;
    use tauri::test::mock_app;

    use super::*;

    fn folders(folders: &[&str]) -> IgnoreList {
        IgnoreList {
            folders: folders.iter().map(|&folder| folder.to_owned()).collect(),
            launchers: Vec::new(),
        }
    }

    #[test]
    fn the_commands_read_save_and_apply_the_list() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join(nakama_core::ignore::IGNORE_FILE);
        let ignore = Arc::new(Ignore::load(file.clone(), Some(dir.path().to_path_buf())));
        let app = mock_app();
        app.manage(SessionReader::unavailable().with_ignore(Arc::clone(&ignore)));

        assert_eq!(get_ignore_list(app.state()), IgnoreList::default());
        let saved = async_runtime::block_on(set_ignore_list(
            app.state(),
            folders(&["~/Agent App/agent/", " ", "~/Agent App/agent/"]),
        ))
        .unwrap();
        assert_eq!(saved, folders(&["~/Agent App/agent/"]));
        assert_eq!(get_ignore_list(app.state()), saved);
        let task = dir.path().join("Agent App/agent/task-1");
        assert!(ignore.matcher().hides_folder(&task.to_string_lossy()));
        // Saved for the next launch.
        assert_eq!(
            Ignore::load(file, Some(dir.path().to_path_buf())).list(),
            saved.into()
        );

        let error =
            async_runtime::block_on(set_ignore_list(app.state(), folders(&["agent"]))).unwrap_err();
        assert!(
            matches!(error, IgnoreListError::Invalid { .. }),
            "{error:?}"
        );
        assert!(ignore.matcher().hides_folder(&task.to_string_lossy()));
    }
}
