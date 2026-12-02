//! Pinned projects for the webview (PRD 07 FR-5b, HOM-6): the typed commands that read, pin and
//! unpin Home's project cards. The pins live in the session database
//! ([`nakama_core::store::PinnedProject`]), written through the [`SessionReader`]'s connection.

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
