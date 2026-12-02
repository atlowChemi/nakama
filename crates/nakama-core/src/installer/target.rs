//! The integration target interface (PRD 05 FR-9): a target detects its tool and plans the edits
//! for an [`Action`]. Diffing, applying, verifying, repairing and disconnecting are the same for
//! every target and live in [`Integration`](super::Integration): a target only says what each file
//! should hold, into a [`Workspace`] shared by the integration's targets.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Create,
    Modify,
    Delete,
}

/// One file a plan changes: its text before and after, exactly as it will be written. Every
/// target that edits the file contributes to the one change, so the review screen shows one diff
/// per file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// The targets whose edits are in this change, in the order they planned.
    pub targets: Vec<TargetId>,
    /// The path as configured (a symbolic link is written through).
    pub path: PathBuf,
    /// What the file is for, per target ("Hooks, status line").
    pub purposes: Vec<Purpose>,
    pub kind: ChangeKind,
    /// Where the file is copied before it is written; `None` for a new file, and for a file of
    /// Nakama's own that is removed (its backup is removed with it).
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
    /// The line diff the review screen shows: exactly this change (AC-2).
    #[must_use]
    pub fn diff(&self) -> FileDiff {
        FileDiff::new(
            self.before.as_deref().unwrap_or_default(),
            self.after.as_deref().unwrap_or_default(),
        )
    }
}

/// The files a plan edits, in memory. Targets read and write through it, so a target that edits
/// a file another target already edited in the same plan (the status line target after the hooks
/// target, both in `settings.json`) starts from that target's result, not from the disk.
#[derive(Debug, Default)]
pub struct Workspace {
    files: Vec<Staged>,
}

#[derive(Debug)]
struct Staged {
    path: PathBuf,
    snapshot: Snapshot,
    before: Option<String>,
    text: Option<String>,
    mode: u32,
    targets: Vec<TargetId>,
    purposes: Vec<Purpose>,
    discard_backup: bool,
}

impl Workspace {
    fn staged(&mut self, path: &Path) -> Result<&mut Staged, InstallError> {
        if let Some(i) = self.files.iter().position(|f| f.path == path) {
            return Ok(&mut self.files[i]);
        }
        let snapshot = files::read(path)?;
        let before = match &snapshot.bytes {
            Some(bytes) => {
                Some(
                    String::from_utf8(bytes.clone()).map_err(|_| InstallError::NotUtf8 {
                        path: path.to_owned(),
                    })?,
                )
            }
            None => None,
        };
        self.files.push(Staged {
            path: path.to_owned(),
            mode: snapshot.mode,
            text: before.clone(),
            before,
            snapshot,
            targets: Vec::new(),
            purposes: Vec::new(),
            discard_backup: false,
        });
        Ok(self.files.last_mut().expect("just pushed"))
    }

    /// The file's text as planned so far: as on disk, or as an earlier target left it. `None` when
    /// there is no file.
    ///
    /// # Errors
    ///
    /// [`InstallError`] if the file cannot be read or is not UTF-8.
    pub fn text(&mut self, path: &Path) -> Result<Option<&str>, InstallError> {
        Ok(self.staged(path)?.text.as_deref())
    }

    /// The file's permission bits as planned so far; `None` when there is no file.
    ///
    /// # Errors
    ///
    /// As [`text`](Self::text).
    pub fn mode(&mut self, path: &Path) -> Result<Option<u32>, InstallError> {
        let staged = self.staged(path)?;
        Ok(staged.text.as_ref().map(|_| staged.mode))
    }

    /// Plans `text` with `mode` for `path` (`None` removes the file) on behalf of `target`.
    /// Nothing is recorded when the file would stay as it is.
    ///
    /// # Errors
    ///
    /// As [`text`](Self::text).
    pub fn write(
        &mut self,
        path: &Path,
        target: TargetId,
        purpose: Purpose,
        text: Option<String>,
        mode: u32,
    ) -> Result<(), InstallError> {
        let staged = self.staged(path)?;
        if staged.text == text && (text.is_none() || staged.mode == mode) {
            return Ok(());
        }
        staged.text = text;
        staged.mode = mode;
        if !staged.targets.contains(&target) {
            staged.targets.push(target);
        }
        if !staged.purposes.contains(&purpose) {
            staged.purposes.push(purpose);
        }
        Ok(())
    }

    /// When `path` is removed, removes its backup too instead of updating it: for a file Nakama
    /// owns outright, which leaves nothing behind on Disconnect.
    ///
    /// # Errors
    ///
    /// As [`text`](Self::text).
    pub fn discard_backup(&mut self, path: &Path) -> Result<(), InstallError> {
        self.staged(path)?.discard_backup = true;
        Ok(())
    }

    /// The files that change, in the order they were first read.
    pub(crate) fn into_changes(self) -> Vec<FileChange> {
        self.files
            .into_iter()
            .filter_map(|f| {
                let mode_changed =
                    f.before.is_some() && f.text.is_some() && f.snapshot.mode != f.mode;
                if f.before == f.text && !mode_changed {
                    return None;
                }
                let kind = match (&f.before, &f.text) {
                    (None, _) => ChangeKind::Create,
                    (Some(_), Some(_)) => ChangeKind::Modify,
                    (Some(_), None) => ChangeKind::Delete,
                };
                let discard = f.discard_backup && f.text.is_none();
                Some(FileChange {
                    targets: f.targets,
                    backup: (f.before.is_some() && !discard).then(|| files::backup_path(&f.path)),
                    path: f.path,
                    purposes: f.purposes,
                    kind,
                    before: f.before,
                    after: f.text,
                    mode: f.mode,
                    snapshot: f.snapshot,
                })
            })
            .collect()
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
    /// The guard runs another Nakama build that is still there (a development build, another
    /// copy). Repair leaves it; a Connect from this build points the hooks here.
    OtherHelper { target: TargetId, helper: PathBuf },
    /// The guard needs pointing at this build, but this build runs from a place that goes away
    /// (a disk image, App Translocation), so repair left it. Hooks do nothing until Nakama runs
    /// from its installed place, or a Connect points them here.
    TemporaryLocation { target: TargetId, helper: PathBuf },
    /// Every Claude Code that reads the settings now has this hook, and Nakama has not installed
    /// it (a newer Claude Code, or one Nakama took out for an older one). A repair adds no hook
    /// on its own (INS-8): a Connect, which the user reviews, does.
    Available { target: TargetId, entry: String },
    /// Every Claude Code that reads the settings runs hooks in exec form (Q35), but Nakama's are
    /// shell command lines. A Connect, which the user reviews, rewrites them.
    NewForm { target: TargetId },
    /// Nakama took this hook out on its own: a Claude Code that reads the settings is too old for
    /// it. It comes back through a Connect once every reader has it ([`Finding::Available`]).
    Retired { target: TargetId, entry: String },
    /// Nothing of Nakama's is left in the file although it is connected: no session reports. A
    /// Connect puts the hooks back; a Disconnect forgets them.
    NoHooks { target: TargetId },
}

impl Finding {
    /// Whether it leaves the integration short of working, or waiting on a change the user
    /// reviews, so it needs the user's attention.
    #[must_use]
    pub fn needs_attention(&self) -> bool {
        matches!(
            self,
            Self::TemporaryLocation { .. }
                | Self::Available { .. }
                | Self::NewForm { .. }
                | Self::NoHooks { .. }
        )
    }
}

/// One target's part of a plan, besides the file edits it made in the [`Workspace`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetPlan {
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

    /// Plans the edits `action` needs into `files`, from the files as planned so far and the
    /// stored `marker`. Writes nothing to disk. On an error, the target must have left `files` as
    /// it found it (edit in memory, write to `files` last).
    ///
    /// # Errors
    ///
    /// [`InstallError`] if a file cannot be read or edited (not strict JSON, an unexpected shape).
    fn plan(
        &self,
        action: Action,
        marker: &TargetMarker,
        files: &mut Workspace,
    ) -> Result<TargetPlan, InstallError>;

    /// Checks a file change a repair planned, before anything is written: a repair may change only
    /// what is Nakama's in this target's files (PRD 05 FR-2, FR-6). Called for every change this
    /// target contributed to, with the file as the plan read it, and the target's marker before
    /// the plan (`old`) and as the plan would store it (`new`). The default accepts it.
    ///
    /// A target that shares a file with another (the status line target in `settings.json`, PRD
    /// 10) must leave the other target's part alone here, or compare only its own.
    ///
    /// # Errors
    ///
    /// [`InstallError::Unexpected`] when the change touches something that is not Nakama's: the
    /// whole repair is refused and nothing is written.
    fn check_repair(
        &self,
        change: &FileChange,
        old: &TargetMarker,
        new: &TargetMarker,
    ) -> Result<(), InstallError> {
        let _ = (change, old, new);
        Ok(())
    }
}
