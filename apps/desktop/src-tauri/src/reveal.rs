//! Reveal transcript in Finder (CNV-4, PRD 08 FR-10 and AC-7): the details rail's button selects
//! a session's transcript file in a Finder window.
//!
//! The webview names the session, never a path: the command looks the session up through the
//! [`SessionReader`] (so an ignored session has none) and takes the transcript path its events
//! reported. Only an absolute path to a `.jsonl` file that exists, with no `..` in it, is shown,
//! and Finder only selects it: nothing is opened or read. Showing it is [`Finder`]'s job, which the app sets to `AppKit`'s
//! `NSWorkspace` ([`Finder::for_this_app`]) and tests replace.

use std::path::{Component, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nakama_schema::SessionKey;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Runtime, State, async_runtime};

use crate::sessions::{SessionReader, SessionSummary, SessionsError};

/// How long the command waits for the main thread to hand the file to Finder.
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(5);

/// Shows a file selected in Finder, on whatever thread calls it; `Err` says why it could not.
type Select = dyn Fn(PathBuf) -> Result<(), String> + Send + Sync;

/// What selects a file in Finder. Kept in Tauri's state.
#[derive(Clone)]
pub struct Finder(Arc<Select>);

impl std::fmt::Debug for Finder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Finder").finish_non_exhaustive()
    }
}

impl Finder {
    /// Selects files through `select`.
    pub fn new(select: impl Fn(PathBuf) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(select))
    }

    /// The app's own: `NSWorkspace`'s `selectFile:inFileViewerRootedAtPath:` on the main thread
    /// (`AppKit` wants it there). Elsewhere than macOS, it always fails.
    pub fn for_this_app<R: Runtime>(app: &AppHandle<R>) -> Self {
        let app = app.clone();
        Self::new(move |path| {
            let (done, result) = std::sync::mpsc::channel();
            app.run_on_main_thread(move || {
                let _ = done.send(select_on_main_thread(&path));
            })
            .map_err(|error| error.to_string())?;
            result
                .recv_timeout(MAIN_THREAD_WAIT)
                .map_err(|_| "the main thread did not answer".to_owned())?
        })
    }
}

#[cfg(target_os = "macos")]
fn select_on_main_thread(path: &std::path::Path) -> Result<(), String> {
    let main_thread =
        objc2::MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_owned())?;
    if crate::macos::select_in_finder(main_thread, path) {
        Ok(())
    } else {
        Err("Finder did not show the file".to_owned())
    }
}

#[cfg(not(target_os = "macos"))]
fn select_on_main_thread(_path: &std::path::Path) -> Result<(), String> {
    Err("Finder is only on macOS".to_owned())
}

/// Why the transcript could not be revealed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RevealError {
    /// The session database could not be opened at startup.
    Unavailable,
    /// Reading the database failed.
    Storage {
        /// What went wrong.
        message: String,
    },
    /// Nakama has no such session (or the ignore list hides it).
    NoSession,
    /// The session's agent reported no transcript file, or not as an absolute `.jsonl` path with
    /// no `..`.
    NoTranscript,
    /// The transcript file is not there (deleted, or not written yet).
    Missing {
        /// The path the agent reported.
        path: String,
    },
    /// Finder could not show it.
    Failed {
        /// What went wrong.
        message: String,
    },
}

impl From<SessionsError> for RevealError {
    fn from(error: SessionsError) -> Self {
        match error {
            SessionsError::Unavailable => Self::Unavailable,
            SessionsError::Storage { message } => Self::Storage { message },
        }
    }
}

/// The transcript file to reveal for `session`: the path its agent reported, when it is an
/// absolute path to a `.jsonl` file with no `..` in it, and a file is there.
fn transcript_of(session: Option<SessionSummary>) -> Result<PathBuf, RevealError> {
    let reported = session
        .ok_or(RevealError::NoSession)?
        .transcript_path
        .ok_or(RevealError::NoTranscript)?;
    let path = PathBuf::from(&reported);
    let transcript = path.is_absolute()
        && path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        && !path
            .components()
            .any(|component| component == Component::ParentDir);
    if !transcript {
        return Err(RevealError::NoTranscript);
    }
    if !path.is_file() {
        return Err(RevealError::Missing { path: reported });
    }
    Ok(path)
}

/// Selects the session's transcript file in Finder (PRD 08 FR-10, AC-7): the file its agent
/// reported, which must exist. Opens and reads nothing. Rejects with a `RevealError` saying why
/// it could not.
#[tauri::command]
#[specta::specta]
pub async fn reveal_transcript(
    reader: State<'_, SessionReader>,
    finder: State<'_, Finder>,
    key: SessionKey,
) -> Result<(), RevealError> {
    let session = reader.get(key).await?;
    let finder = finder.inner().clone();
    async_runtime::spawn_blocking(move || {
        let path = transcript_of(session)?;
        (finder.0)(path).map_err(|message| RevealError::Failed { message })
    })
    .await
    .map_err(|error| RevealError::Failed {
        message: error.to_string(),
    })?
}

#[cfg(test)]
mod tests;
