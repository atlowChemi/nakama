//! The repairs list (PRD 05 FR-6): every file a repair changed, kept for Settings' Integrations
//! section (INS-7a) to list.
//!
//! One JSON file in the markers directory, `installer/repairs.json`, mode 0600, written
//! atomically. It keeps the newest [`KEEP`] repairs, oldest first, and what the last launch
//! wrote, so the next launch can tell a repair that something keeps undoing.
//!
//! ```json
//! { "repairs": [{ "atMs": 1764500000000, "path": "…/settings.json", "targets": ["claude-code-hooks"],
//!                 "kind": "modify", "backup": "…/settings.json.nakama-backup", "written": "9f…" }],
//!   "lastLaunch": [{ "path": "…/settings.json", "written": "9f…" }] }
//! ```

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
    /// A hash of the text written ([`content_hash`]).
    pub written: String,
}

/// A file and the hash of what a repair wrote to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub path: PathBuf,
    pub written: String,
}

impl Written {
    /// What `change` writes.
    #[must_use]
    pub fn of(change: &FileChange) -> Self {
        Self {
            path: change.path.clone(),
            written: content_hash(change.after.as_deref()),
        }
    }
}

/// A short, stable hash of a file's text (64-bit FNV-1a, in hex); of `None`, a removed file, a
/// fixed word. Only compares two writes of Nakama's; it is no security measure.
#[must_use]
pub fn content_hash(text: Option<&str>) -> String {
    let Some(text) = text else {
        return "removed".to_owned();
    };
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// The file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    #[serde(default)]
    repairs: Vec<Repair>,
    /// What the last launch check that ran repaired; empty when it repaired nothing.
    #[serde(default)]
    last_launch: Vec<Written>,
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
            written: content_hash(change.after.as_deref()),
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

    fn read(&self) -> Result<List, InstallError> {
        let Some(bytes) = files::read(&self.path)?.bytes else {
            return Ok(List::default());
        };
        serde_json::from_slice(&bytes).map_err(|error| InstallError::Marker {
            path: self.path.clone(),
            message: error.to_string(),
        })
    }

    /// The repairs recorded, oldest first; empty when none are.
    ///
    /// # Errors
    ///
    /// [`InstallError::Marker`] if the file is not a repairs list; [`InstallError::Io`].
    pub fn load(&self) -> Result<Vec<Repair>, InstallError> {
        Ok(self.read()?.repairs)
    }

    /// What the last launch check repaired.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load).
    pub fn last_launch(&self) -> Result<Vec<Written>, InstallError> {
        Ok(self.read()?.last_launch)
    }

    /// Records a launch check's `repairs` (none, when it found nothing to repair): appended to
    /// the list, keeping the newest [`KEEP`], and remembered as the last launch's. A list that
    /// cannot be read is started again: it is a record for the user, not state anything depends
    /// on. Writes nothing when nothing changes.
    ///
    /// # Errors
    ///
    /// [`InstallError::Io`] if the list cannot be written.
    pub fn record_launch(&self, repairs: &[Repair]) -> Result<(), InstallError> {
        let mut list = self.read().unwrap_or_default();
        let last_launch: Vec<Written> = repairs
            .iter()
            .map(|r| Written {
                path: r.path.clone(),
                written: r.written.clone(),
            })
            .collect();
        if repairs.is_empty() && list.last_launch.is_empty() {
            return Ok(());
        }
        list.repairs.extend_from_slice(repairs);
        let excess = list.repairs.len().saturating_sub(KEEP);
        list.repairs.drain(..excess);
        list.last_launch = last_launch;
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
