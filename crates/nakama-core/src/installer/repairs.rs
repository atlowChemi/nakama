//! The repairs list (PRD 05 FR-6): every file a repair changed, kept for Settings' Integrations
//! section (INS-7a) to list.
//!
//! One JSON file in the markers directory, `installer/repairs.json`, mode 0600, written
//! atomically. It keeps the newest [`KEEP`] repairs, oldest first.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::error::InstallError;
use super::files;
use super::target::{ChangeKind, FileChange};

/// How many repairs the list keeps.
pub const KEEP: usize = 50;

/// The list's file name in the markers directory.
pub const FILE_NAME: &str = "repairs.json";

/// Mode of the list: only the user may read it (it names files in the home directory).
const MODE: u32 = 0o600;

/// One file a repair changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repair {
    /// When it was written, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub path: PathBuf,
    /// The targets whose entries it brought up to date (`nakama-hook`, `claude-code-hooks`).
    pub targets: Vec<String>,
    pub kind: ChangeKind,
    /// Where the file was copied before the write; `None` when there was no file.
    pub backup: Option<PathBuf>,
}

impl Repair {
    /// The entry for `change`, written at `at_ms`.
    #[must_use]
    pub fn of(change: &FileChange, at_ms: u64) -> Self {
        Self {
            at_ms,
            path: change.path.clone(),
            targets: change.targets.iter().map(|t| t.0.to_owned()).collect(),
            kind: change.kind,
            backup: change.backup.clone(),
        }
    }
}

/// The time now, in milliseconds since the Unix epoch.
#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Loads and appends to the repairs list.
#[derive(Debug, Clone)]
pub struct RepairLog {
    path: PathBuf,
}

impl RepairLog {
    /// The list stored at `path`.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The repairs recorded, oldest first; empty when none are.
    ///
    /// # Errors
    ///
    /// [`InstallError::Marker`] if the file is not a repairs list; [`InstallError::Io`].
    pub fn load(&self) -> Result<Vec<Repair>, InstallError> {
        let Some(bytes) = files::read(&self.path)?.bytes else {
            return Ok(Vec::new());
        };
        serde_json::from_slice(&bytes).map_err(|error| InstallError::Marker {
            path: self.path.clone(),
            message: error.to_string(),
        })
    }

    /// Appends `repairs`, keeping the newest [`KEEP`]. A list that cannot be read is started
    /// again: it is a record for the user, not state anything depends on.
    ///
    /// # Errors
    ///
    /// [`InstallError::Io`] if the list cannot be written.
    pub fn record(&self, repairs: &[Repair]) -> Result<(), InstallError> {
        if repairs.is_empty() {
            return Ok(());
        }
        let mut list = self.load().unwrap_or_default();
        list.extend_from_slice(repairs);
        let excess = list.len().saturating_sub(KEEP);
        list.drain(..excess);
        if let Some(dir) = self.path.parent() {
            files::create_dir(dir).map_err(InstallError::io(dir))?;
        }
        let mut bytes = serde_json::to_vec_pretty(&list).map_err(|error| InstallError::Marker {
            path: self.path.clone(),
            message: error.to_string(),
        })?;
        bytes.push(b'\n');
        files::write_atomic(&self.path, &bytes, MODE, &mut |_| Ok(()))
            .map_err(InstallError::io(&self.path))
    }
}
