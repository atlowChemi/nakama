//! The integration target interface (PRD 05 FR-9): a target detects its tool and plans the edits
//! for an [`Action`]. Diffing, applying, verifying, repairing and disconnecting are the same for
//! every target and live in [`Integration`](super::Integration): a target only says what each file
//! should hold.

use std::path::PathBuf;

use serde::Serialize;

use super::diff::FileDiff;
use super::error::InstallError;
use super::files::{self, Snapshot};
use super::marker::TargetMarker;

/// A target's stable name. Also the install marker's file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct TargetId(pub &'static str);

/// What a plan is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Add every entry, including ones the user removed before (FR-6: only Connect restores them).
    Connect,
    /// Bring Nakama's entries up to date (a moved app, a new hook form), keep the guard script in
    /// place, and leave out entries the user removed (FR-6).
    Repair,
    /// Remove every entry Nakama's tags find, and the files Nakama created.
    Disconnect,
}

/// What a file is for, as the review screen lists it ("Hooks", "New file").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Purpose {
    /// Claude Code's hook entries in `settings.json`.
    Hooks,
    /// The guard script, `~/.nakama/bin/nakama-hook`.
    GuardScript,
}

/// Whether a file is created, changed or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Create,
    Modify,
    Delete,
}

/// One file a plan changes: its text before and after, exactly as it will be written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub target: TargetId,
    /// The path as configured (a symbolic link is written through).
    pub path: PathBuf,
    pub purpose: Purpose,
    pub kind: ChangeKind,
    /// Where the file is copied before it is written; `None` for a new file.
    pub backup: Option<PathBuf>,
    /// The text now; `None` for a new file.
    pub before: Option<String>,
    /// The text after; `None` when the file is removed.
    pub after: Option<String>,
    /// The permission bits the file is written with.
    pub mode: u32,
    #[serde(skip)]
    pub(crate) snapshot: Snapshot,
}

impl FileChange {
    /// A change from what `snapshot` read to `after`. `None` when nothing changes.
    pub(crate) fn new(
        target: TargetId,
        path: PathBuf,
        purpose: Purpose,
        snapshot: Snapshot,
        before: Option<String>,
        after: Option<String>,
        mode: u32,
    ) -> Option<Self> {
        let same_mode = snapshot.bytes.is_none() || after.is_none() || snapshot.mode == mode;
        if before == after && same_mode {
            return None;
        }
        let kind = match (&before, &after) {
            (None, _) => ChangeKind::Create,
            (Some(_), Some(_)) => ChangeKind::Modify,
            (Some(_), None) => ChangeKind::Delete,
        };
        Some(Self {
            target,
            backup: before.as_ref().map(|_| files::backup_path(&path)),
            path,
            purpose,
            kind,
            before,
            after,
            mode,
            snapshot,
        })
    }

    /// The line diff the review screen shows: exactly this change (AC-2).
    #[must_use]
    pub fn diff(&self) -> FileDiff {
        FileDiff::new(
            self.before.as_deref().unwrap_or_default(),
            self.after.as_deref().unwrap_or_default(),
        )
    }
}

/// Something a plan found that is not a file change, for the review screen and Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Finding {
    /// The user removed an entry Nakama installed. Repair leaves it out; Connect adds it back.
    RemovedByUser { target: TargetId, entry: String },
    /// A Nakama handler sits inside a hook group of the user's own, so Connect adds no group of
    /// its own for the event; Disconnect takes out just that handler.
    InUserGroup { target: TargetId, entry: String },
}

/// One target's part of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetPlan {
    pub changes: Vec<FileChange>,
    /// The marker to store once the changes are written.
    pub marker: TargetMarker,
    pub findings: Vec<Finding>,
}

/// Whether a target's tool is on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub installed: bool,
}

/// An integration target.
pub trait Target {
    fn id(&self) -> TargetId;

    /// Whether the tool this target configures is installed.
    fn detect(&self) -> Detection;

    /// The edits `action` needs, from the files as they are now and the stored `marker`. Writes
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`InstallError`] if a file cannot be read or edited (not strict JSON, an unexpected shape).
    fn plan(&self, action: Action, marker: &TargetMarker) -> Result<TargetPlan, InstallError>;
}
