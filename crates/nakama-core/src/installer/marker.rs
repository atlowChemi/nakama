//! The install marker (PRD 05 FR-6): what Nakama installed per target, so repair can tell an
//! entry the user removed from one never installed, and Disconnect can undo its edits byte for
//! byte (INS-P1).
//!
//! One JSON file per target in the support directory (spec question Q6),
//! `~/Library/Application Support/dev.atlow.nakama/installer/<target>.json`, mode 0600, written
//! atomically. It is Nakama's state, not something other tools read, so it lives there rather than
//! in `~/.nakama`. Its absence means nothing is recorded; Disconnect removes it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::InstallError;
use super::files;
use super::json_edit::EditMarker;
use super::target::TargetId;
use super::targets::claude_hooks::HookForm;

/// Mode of a marker file: only the user may read it.
const MARKER_MODE: u32 = 0o600;

/// What one target installed.
///
/// ```json
/// {
///   "entries": ["PermissionRequest", "SessionStart", "Stop"],
///   "hookForm": "exec",
///   "files": {
///     "/Users/me/.claude/settings.json": {
///       "edits": { "created": [["hooks", "StopFailure"]], "filled": [{ "path": ["hooks", "Stop"], "interior": "\n    " }] }
///     }
///   }
/// }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetMarker {
    /// The entries Nakama installed and has not been asked to remove: hook events for the hooks
    /// target, `"guard"` for the guard script. An entry recorded here but missing from the file
    /// was removed by the user; repair reports it and leaves it out.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub entries: BTreeSet<String>,
    /// Per file Nakama edited, by path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<PathBuf, FileMarker>,
    /// The hooks target's form at its last Connect or repair with a known version (Q35). With an
    /// unknown version, entries added later use it, so they match the installed ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_form: Option<HookForm>,
    /// Entries Nakama installed and then took out on its own, because a Claude Code that reads
    /// the file is too old for them (INS-8). The integration stays connected; once every reader
    /// has them again, the status asks for a Connect, which puts them back.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub retired: BTreeSet<String>,
}

impl TargetMarker {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.files.is_empty()
            && self.hook_form.is_none()
            && self.retired.is_empty()
    }

    /// The marker for `path`, or an empty one.
    #[must_use]
    pub fn file(&self, path: &Path) -> FileMarker {
        self.files.get(path).cloned().unwrap_or_default()
    }
}

/// What Nakama did to one file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMarker {
    /// Nakama created the file: Disconnect removes it again once nothing but Nakama's edits was
    /// in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub created: bool,
    /// The JSON editor's record of created keys and filled containers (INS-1).
    #[serde(default, skip_serializing_if = "EditMarker::is_empty")]
    pub edits: EditMarker,
}

impl FileMarker {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.created && self.edits.is_empty()
    }
}

/// Loads and saves target markers in one directory.
#[derive(Debug, Clone)]
pub struct MarkerStore {
    dir: PathBuf,
}

impl MarkerStore {
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The directory the markers are stored in.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The marker file for `target`.
    #[must_use]
    pub fn path(&self, target: TargetId) -> PathBuf {
        self.dir.join(format!("{}.json", target.0))
    }

    /// The stored marker, or an empty one if none is stored.
    ///
    /// # Errors
    ///
    /// [`InstallError::Marker`] if the file is not a marker; [`InstallError::Io`].
    pub fn load(&self, target: TargetId) -> Result<TargetMarker, InstallError> {
        let path = self.path(target);
        let Some(bytes) = files::read(&path)?.bytes else {
            return Ok(TargetMarker::default());
        };
        serde_json::from_slice(&bytes).map_err(|error| InstallError::Marker {
            path,
            message: error.to_string(),
        })
    }

    /// Stores `marker`, or removes the file when it is empty.
    ///
    /// # Errors
    ///
    /// [`InstallError::Io`].
    pub fn save(&self, target: TargetId, marker: &TargetMarker) -> Result<(), InstallError> {
        let path = self.path(target);
        if marker.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(InstallError::io(&path)(error))
                }
                _ => Ok(()),
            };
        }
        files::create_dir(&self.dir).map_err(InstallError::io(&self.dir))?;
        let mut bytes =
            serde_json::to_vec_pretty(marker).map_err(|error| InstallError::Marker {
                path: path.clone(),
                message: error.to_string(),
            })?;
        bytes.push(b'\n');
        files::write_atomic(&path, &bytes, MARKER_MODE, &mut |_| Ok(()))
            .map_err(InstallError::io(&path))
    }
}
