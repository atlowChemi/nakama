//! Pinned projects for the webview (PRD 07 FR-5b, HOM-6): the typed commands that read, pin and
//! unpin Home's project cards. The pins live in the session database
//! ([`nakama_core::store::PinnedProject`]), written through a connection of the [`SessionReader`]'s
//! own, apart from its reads. The store checks each key (`project_key`): an absolute folder path.

use nakama_schema::Timestamp;
use serde::Serialize;
use specta::Type;
use tauri::State;

use crate::sessions::{SessionReader, SessionsError};

/// A project pinned on Home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PinnedProject {
    /// The project's folder, as Home keys its card (`ProjectLocation.key`, else the project folder).
    pub project: String,
    /// When it was pinned, in microseconds since 1970.
    pub pinned_at: Timestamp,
}

impl From<nakama_core::store::PinnedProject> for PinnedProject {
    fn from(pin: nakama_core::store::PinnedProject) -> Self {
        Self {
            project: pin.project,
            pinned_at: pin.pinned_at,
        }
    }
}

fn convert(pins: Vec<nakama_core::store::PinnedProject>) -> Vec<PinnedProject> {
    pins.into_iter().map(PinnedProject::from).collect()
}

/// Lists the pinned projects, the first pinned first. Rejects with a `SessionsError` when the
/// database is unavailable or cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn list_pinned_projects(
    reader: State<'_, SessionReader>,
) -> Result<Vec<PinnedProject>, SessionsError> {
    reader.pinned_projects().await.map(convert)
}

/// Pins a project, after every project already pinned (one already pinned keeps its place), and
/// returns every pinned project. Rejects with a `SessionsError` when the database is unavailable
/// or cannot be written.
#[tauri::command]
#[specta::specta]
pub async fn pin_project(
    reader: State<'_, SessionReader>,
    project: String,
) -> Result<Vec<PinnedProject>, SessionsError> {
    reader.pin_project(project).await.map(convert)
}

/// Unpins a project and returns every pinned project. Rejects with a `SessionsError` when the
/// database is unavailable or cannot be written.
#[tauri::command]
#[specta::specta]
pub async fn unpin_project(
    reader: State<'_, SessionReader>,
    project: String,
) -> Result<Vec<PinnedProject>, SessionsError> {
    reader.unpin_project(project).await.map(convert)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nakama_core::store::{DATABASE_FILE, Store};
    use tauri::async_runtime;
    use tempfile::TempDir;

    use super::*;

    fn reader(dir: &TempDir) -> SessionReader {
        let path = dir.path().join(DATABASE_FILE);
        // The ingest server opens and migrates the database first.
        drop(Store::open(&path).unwrap());
        SessionReader::open(&path, Arc::default())
    }

    fn names(pins: &[PinnedProject]) -> Vec<&str> {
        pins.iter().map(|pin| pin.project.as_str()).collect()
    }

    #[test]
    fn pins_are_stored_by_their_key_as_written_once() {
        let dir = TempDir::new().unwrap();
        let reader = reader(&dir);

        let pins = async_runtime::block_on(reader.pin_project("/repos/app /".to_owned()))
            .unwrap()
            .into_iter()
            .map(PinnedProject::from)
            .collect::<Vec<_>>();
        // The trailing slash goes; the space at the end of the folder's name stays.
        assert_eq!(names(&pins), ["/repos/app "]);
        let listed = async_runtime::block_on(reader.pinned_projects()).unwrap();
        assert_eq!(listed.len(), 1);
        let left = async_runtime::block_on(reader.unpin_project("/repos/app ".to_owned())).unwrap();
        assert!(left.is_empty());
    }

    #[test]
    fn an_invalid_project_is_refused_with_a_message() {
        let dir = TempDir::new().unwrap();
        let reader = reader(&dir);
        for invalid in ["", " /repos/app", "relative/app", "~/app"] {
            let error =
                async_runtime::block_on(reader.pin_project(invalid.to_owned())).unwrap_err();
            assert!(
                matches!(&error, SessionsError::Storage { message } if message.starts_with("not a project folder")),
                "{invalid:?}: {error:?}"
            );
        }
        assert!(
            async_runtime::block_on(reader.pinned_projects())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn without_a_database_pins_are_unavailable() {
        let reader = SessionReader::unavailable();
        assert!(matches!(
            async_runtime::block_on(reader.pin_project("/repos/app".to_owned())),
            Err(SessionsError::Unavailable)
        ));
    }
}
