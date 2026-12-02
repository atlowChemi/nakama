//! The installer (PRD 05): adds Nakama's entries to agents' config files and removes them again.
//!
//! - [`json_edit`] edits a JSON file's text while keeping every other byte (INS-1).
//! - A [`Target`] plans the edits for one file or entry kind: the [`GuardTarget`] writes the guard
//!   script, the [`ClaudeHooksTarget`] Claude Code's hook entries.
//! - An [`Integration`] groups the targets one Connect applies together (Claude Code: the guard
//!   script, then the hooks) and does the rest for all of them: [`plan`](Integration::plan) (the
//!   review screen's preview, [`FileChange::diff`] per file), [`apply`](Integration::apply),
//!   [`verify`](Integration::verify), [`repair`](Integration::repair) and Disconnect (a plan for
//!   [`Action::Disconnect`]).
//!
//! Every write backs the file up first and is atomic ([`files`]), and each target's
//! [`TargetMarker`] is stored in the support directory ([`marker`]).
//!
//! On every launch the app calls [`Integration::repair_on_launch`] (INS-4): verify, then a repair
//! of Nakama's own fields only, refused when a file is not as Nakama left it, and recorded in the
//! [`repairs`] list for Settings.

pub mod claude_versions;
pub mod diff;
pub mod error;
pub mod files;
pub mod guard;
pub mod json_edit;
pub mod managed;
pub mod marker;
pub mod paths;
pub mod repairs;
pub mod reporting;
pub mod target;
pub mod targets;

#[cfg(test)]
mod tests;

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

pub use claude_versions::{ClaudeCodeVersions, ClaudeKind, ClaudeProcess, Reader};
pub use diff::{DiffLine, DiffRow, FileDiff, LineKind};
pub use error::InstallError;
pub use guard::{GuardTarget, guard_script};
pub use managed::{HookBlock, HookPolicy, ManagedSettings};
pub use marker::{FileMarker, MarkerStore, TargetMarker};
pub use paths::Paths;
pub use repairs::{Repair, RepairLog};
pub use reporting::{QUIET_AFTER, Reporting, ReportingInput};
pub use target::{
    Action, ChangeKind, Detection, FileChange, Finding, Purpose, Target, TargetId, TargetPlan,
    Workspace,
};
pub use targets::claude_hooks::{ClaudeCodeVersion, ClaudeHooksTarget, HookForm, hook_form};

/// A plan for one integration: every file the action changes, in the order they are written.
///
/// It serializes for the review screen, but cannot be rebuilt from that: the snapshots the
/// staleness check compares and the markers to store are not serialized. Keep the `Plan` in the
/// backend between preview and confirm, and apply that same value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub action: Action,
    pub changes: Vec<FileChange>,
    pub findings: Vec<Finding>,
    /// Each target's marker before and after, stored by [`Integration::apply`].
    #[serde(skip)]
    markers: Vec<MarkerUpdate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MarkerUpdate {
    target: TargetId,
    old: TargetMarker,
    new: TargetMarker,
}

impl Plan {
    /// Whether applying it would write nothing: no file changes and no marker to update.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.markers.iter().all(|m| m.old == m.new)
    }

    /// Added and removed lines over all files, for the review screen's header ("+15 −1").
    #[must_use]
    pub fn totals(&self) -> (usize, usize) {
        self.changes
            .iter()
            .map(FileChange::diff)
            .fold((0, 0), |(a, r), d| (a + d.added, r + d.removed))
    }
}

/// An integration's state, from [`Integration::verify`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub targets: Vec<TargetHealth>,
    /// Why Claude Code would not run the hooks even when every target is connected: a managed
    /// policy or the user's `disableAllHooks` (PRD 05 FR-7). Read on every verify, so a policy
    /// that arrives after Connect is flagged.
    pub hooks_blocked: Vec<HookBlock>,
    /// Managed settings files that are present but cannot be parsed, with why. Claude Code
    /// refuses to start with one, so no session reports until it is fixed.
    pub unreadable_policy: Vec<(PathBuf, String)>,
    /// Whether a running agent's sessions are reporting (spec question Q40): a running Claude Code
    /// that sends no event for a while is "not reporting", which no file check can see.
    /// [`verify`](Integration::verify) leaves it [`Reporting::NotChecked`]: it needs the running
    /// processes and the last batch ingest received, which the caller reads and passes to
    /// [`with_reporting`](Self::with_reporting) (INS-9).
    pub reporting: Reporting,
}

impl Health {
    /// Whether every target is connected and up to date.
    #[must_use]
    pub fn connected(&self) -> bool {
        !self.targets.is_empty()
            && self
                .targets
                .iter()
                .all(|t| t.state == TargetState::Connected)
    }

    /// Whether Claude Code reminds Nakama of permission prompts still open after 6 s: the hooks
    /// target is connected, Nakama's `Notification` hook is in it (not removed by the user, not
    /// taken out for an older Claude Code, not still to be added), and Claude Code would run
    /// hooks. Only then does a prompt with no reminder count as answered (HKH-9,
    /// [`crate::answered`]): without the reminder, every prompt would look answered.
    #[must_use]
    pub fn reminds_permissions(&self) -> bool {
        const NOTIFICATION: &str = "Notification";
        let runs = self.hooks_blocked.is_empty() && self.unreadable_policy.is_empty();
        runs && self.targets.iter().any(|target| {
            target.target == ClaudeHooksTarget::ID
                && target.state == TargetState::Connected
                && !target.findings.iter().any(|finding| match finding {
                    Finding::RemovedByUser { entry, .. }
                    | Finding::Retired { entry, .. }
                    | Finding::Available { entry, .. } => entry == NOTIFICATION,
                    Finding::NoHooks { .. } => true,
                    _ => false,
                })
        })
    }

    /// This health with [`reporting`](Self::reporting) checked against `input`
    /// ([`reporting::check`]). Only a connected integration whose hooks Claude Code would run is
    /// checked: blocked hooks and an unreadable policy are reported on their own, and anything
    /// else needs a repair or a Connect first.
    #[must_use]
    pub fn with_reporting(mut self, input: &ReportingInput<'_>) -> Self {
        let runs = self.hooks_blocked.is_empty() && self.unreadable_policy.is_empty();
        self.reporting = if runs && self.connected() {
            reporting::check(input)
        } else {
            Reporting::NotChecked
        };
        self
    }
}

/// One target's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetHealth {
    pub target: TargetId,
    pub state: TargetState,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum TargetState {
    /// Nothing is recorded as installed.
    NotConnected,
    /// Installed and up to date.
    Connected,
    /// Installed, but repair would change files (a moved app, a new hook form, a deleted guard).
    NeedsRepair,
    /// The files cannot be checked.
    Error { message: String },
}

/// What [`Integration::repair_on_launch`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRepair {
    /// The files it changed; empty when nothing needed a repair or it was refused.
    pub repaired: Vec<Repair>,
    /// Why it did not repair, when something needed one: a file that is not as Nakama left it
    /// ([`InstallError::Unexpected`]), not strict JSON, or that kept changing. Nothing was
    /// written then.
    pub error: Option<InstallError>,
    /// The state after it.
    pub health: Health,
}

/// How many times a launch repair plans again when a file changed between its plan and its write
/// (Claude Code saving its settings as it starts, say).
const LAUNCH_ATTEMPTS: usize = 3;

/// The targets one Connect applies together, and where their markers are stored.
pub struct Integration {
    pub name: &'static str,
    targets: Vec<Box<dyn Target>>,
    markers: MarkerStore,
    repairs: RepairLog,
    /// What decides whether the integration's hooks run; `None` for an integration without hooks.
    policy: Option<ManagedSettings>,
}

impl std::fmt::Debug for Integration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<TargetId> = self.targets.iter().map(|t| t.id()).collect();
        f.debug_struct("Integration")
            .field("name", &self.name)
            .field("targets", &ids)
            .field("markers", &self.markers)
            .field("repairs", &self.repairs)
            .field("policy", &self.policy)
            .finish()
    }
}

impl Integration {
    /// An integration of `targets`, in the order Connect writes them (Disconnect goes in reverse).
    #[must_use]
    pub fn new(name: &'static str, targets: Vec<Box<dyn Target>>, markers: MarkerStore) -> Self {
        let repairs = RepairLog::new(markers.dir().join(repairs::FILE_NAME));
        Self {
            name,
            targets,
            markers,
            repairs,
            policy: None,
        }
    }

    /// This integration with its hooks governed by `policy`: Connect is refused while it blocks
    /// them, and verify reports it.
    #[must_use]
    pub fn with_policy(mut self, policy: ManagedSettings) -> Self {
        self.policy = Some(policy);
        self
    }

    /// Whether Claude Code would run this integration's hooks. Reads the managed and user
    /// settings; writes nothing.
    #[must_use]
    pub fn hook_policy(&self) -> HookPolicy {
        self.policy
            .as_ref()
            .map(ManagedSettings::hook_policy)
            .unwrap_or_default()
    }

    /// The repairs recorded so far, oldest first.
    ///
    /// # Errors
    ///
    /// As [`RepairLog::load`].
    pub fn repairs(&self) -> Result<Vec<Repair>, InstallError> {
        self.repairs.load()
    }

    /// Claude Code: the guard script, then the hooks in `settings.json` in the form for `version`
    /// (exec form when it is unknown). The status line (PRD 10) and MCP (PRD 12) targets join it
    /// later.
    #[must_use]
    pub fn claude_code(paths: &Paths, version: Option<ClaudeCodeVersion>) -> Self {
        Self::new(
            "Claude Code",
            vec![
                Box::new(GuardTarget::new(paths.guard(), paths.helper.clone())),
                Box::new(ClaudeHooksTarget::new(paths, version)),
            ],
            MarkerStore::new(paths.markers_dir()),
        )
        .with_policy(ManagedSettings::new(paths))
    }

    /// [`claude_code`](Self::claude_code) for the readers in `versions`: the hooks follow the
    /// oldest reader ([`ClaudeCodeVersions::planned`]), and their form the oldest install found
    /// too ([`ClaudeCodeVersions::planned_form`], Q59).
    #[must_use]
    pub fn claude_code_for(paths: &Paths, versions: &ClaudeCodeVersions) -> Self {
        Self::new(
            "Claude Code",
            vec![
                Box::new(GuardTarget::new(paths.guard(), paths.helper.clone())),
                Box::new(
                    ClaudeHooksTarget::new(paths, versions.planned())
                        .with_form_version(versions.planned_form()),
                ),
            ],
            MarkerStore::new(paths.markers_dir()),
        )
        .with_policy(ManagedSettings::new(paths))
    }

    /// [`claude_code_for`](Self::claude_code_for) with the probe's extra hooks
    /// ([`PROBE_EXTRA_EVENTS`](targets::claude_hooks::PROBE_EXTRA_EVENTS)) when `probe_extra_hooks`
    /// is set, for a hook capture (HKH-P1b). Development builds only.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn claude_code_with_probe_hooks(
        paths: &Paths,
        versions: &ClaudeCodeVersions,
        probe_extra_hooks: bool,
    ) -> Self {
        Self::new(
            "Claude Code",
            vec![
                Box::new(GuardTarget::new(paths.guard(), paths.helper.clone())),
                Box::new(
                    ClaudeHooksTarget::new(paths, versions.planned())
                        .with_form_version(versions.planned_form())
                        .with_probe_extra_hooks(probe_extra_hooks),
                ),
            ],
            MarkerStore::new(paths.markers_dir()),
        )
        .with_policy(ManagedSettings::new(paths))
    }

    /// Whether the tool is installed: every target that configures it says so.
    #[must_use]
    pub fn detect(&self) -> Detection {
        Detection {
            installed: self.targets.iter().all(|t| t.detect().installed),
        }
    }

    /// The edits for `action`, from the files as they are now. Writes nothing.
    ///
    /// The targets plan one after another into one [`Workspace`], so two targets that edit the
    /// same file (the hooks and, later, the status line in `settings.json`) build one change and
    /// one diff for it.
    ///
    /// A Connect is refused while Claude Code would not run the hooks (PRD 05 FR-7): it would
    /// write entries that never run. Disconnect and repair still plan.
    ///
    /// # Errors
    ///
    /// [`InstallError::HooksBlocked`] for a blocked Connect; the first target's [`InstallError`]
    /// otherwise. A plan is all or nothing.
    pub fn plan(&self, action: Action) -> Result<Plan, InstallError> {
        if action == Action::Connect {
            let policy = self.hook_policy();
            if let Some(first) = policy.blocks.first() {
                return Err(InstallError::HooksBlocked {
                    path: first.source().to_owned(),
                    blocks: policy.blocks,
                });
            }
        }
        let mut files = Workspace::default();
        let mut findings = Vec::new();
        let mut markers = Vec::new();
        for target in self.ordered(action) {
            let old = self.markers.load(target.id())?;
            let target_plan = target.plan(action, &old, &mut files)?;
            findings.extend(target_plan.findings);
            markers.push(MarkerUpdate {
                target: target.id(),
                old,
                new: target_plan.marker,
            });
        }
        Ok(Plan {
            action,
            changes: files.into_changes(),
            findings,
            markers,
        })
    }

    /// The targets in the order `action` plans and writes them: Connect writes the guard script
    /// before the hooks that run it, Disconnect removes the hooks first.
    fn ordered(&self, action: Action) -> Vec<&dyn Target> {
        let mut targets: Vec<&dyn Target> = self.targets.iter().map(AsRef::as_ref).collect();
        if action == Action::Disconnect {
            targets.reverse();
        }
        targets
    }

    /// Writes `plan`: each file backed up and written atomically, each target's marker stored.
    ///
    /// First every file is checked against what the plan read: if one changed since (the user or
    /// Claude Code wrote it), nothing is written and [`InstallError::Changed`] says to plan again
    /// and show the new preview (PRD 05 FR-1).
    ///
    /// Files are written in the plan's order, each whole. A Connect or repair stores the targets'
    /// markers before writing, so a crash in between still lets Disconnect undo the edits exactly;
    /// a Disconnect stores them after. If a write fails, every target whose files were all written
    /// keeps its new marker and every other target keeps its old one, so the markers match the
    /// files on disk.
    ///
    /// # Errors
    ///
    /// [`InstallError::Changed`], or the first read or write that failed.
    pub fn apply(&self, plan: &Plan) -> Result<(), InstallError> {
        self.apply_with(plan, &mut |_| Ok(()))
    }

    /// [`apply`](Self::apply), calling `hook` just before each file is renamed into place or
    /// removed (tests inject failures there).
    fn apply_with(
        &self,
        plan: &Plan,
        hook: &mut dyn FnMut(&Path) -> io::Result<()>,
    ) -> Result<(), InstallError> {
        for change in &plan.changes {
            if files::read(&change.path)? != change.snapshot {
                return Err(InstallError::Changed {
                    path: change.path.clone(),
                });
            }
        }
        let changed = || plan.markers.iter().filter(|m| m.old != m.new);
        let marker_first = plan.action != Action::Disconnect;
        if marker_first {
            for update in changed() {
                self.markers.save(update.target, &update.new)?;
            }
        }
        let mut failure = None;
        let mut written = 0;
        for change in &plan.changes {
            let after = change.after.as_deref().map(|a| (a.as_bytes(), change.mode));
            // No backup path on a removed file means Nakama's own file: remove its backup too.
            let backup = change.backup.is_some() || change.before.is_none();
            if let Err(error) = files::commit(&change.path, &change.snapshot, after, backup, hook) {
                failure = Some(error);
                break;
            }
            written += 1;
        }
        let done = |target: TargetId| {
            plan.changes[written..]
                .iter()
                .all(|c| !c.targets.contains(&target))
        };
        for update in changed() {
            match (marker_first, done(update.target)) {
                // Best effort: the write error below is what the caller needs to see.
                (true, false) => {
                    let _ = self.markers.save(update.target, &update.old);
                }
                (false, true) => self.markers.save(update.target, &update.new)?,
                _ => {}
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Checks every target against its marker: what a repair would change, and what the user
    /// removed (PRD 05 FR-6). Writes nothing. A target whose files cannot be checked is reported
    /// as an error; the others are still checked.
    #[must_use]
    pub fn verify(&self) -> Health {
        let mut files = Workspace::default();
        let mut results = Vec::new();
        for target in self.ordered(Action::Repair) {
            let result = self.markers.load(target.id()).and_then(|marker| {
                let plan = target.plan(Action::Repair, &marker, &mut files)?;
                Ok((marker, plan.findings))
            });
            results.push((target.id(), result));
        }
        let changes = files.into_changes();
        let targets = results
            .into_iter()
            .map(|(target, result)| {
                let (state, findings) = match result {
                    Err(error) => (
                        TargetState::Error {
                            message: error.to_string(),
                        },
                        Vec::new(),
                    ),
                    Ok((marker, findings)) => {
                        let state = if marker.is_empty() {
                            TargetState::NotConnected
                        } else if changes.iter().any(|c| c.targets.contains(&target))
                            || findings.iter().any(Finding::needs_attention)
                        {
                            TargetState::NeedsRepair
                        } else {
                            TargetState::Connected
                        };
                        (state, findings)
                    }
                };
                TargetHealth {
                    target,
                    state,
                    findings,
                }
            })
            .collect();
        let policy = self.hook_policy();
        Health {
            targets,
            hooks_blocked: policy.blocks,
            unreadable_policy: policy.unreadable,
            reporting: Reporting::NotChecked,
        }
    }

    /// Plans and applies a repair (PRD 05 FR-6): Nakama's entries brought up to date, with
    /// backups, and entries the user removed left out. Returns the plan applied, whose changes are
    /// the repairs Settings lists and whose findings are the removed entries.
    ///
    /// Before writing, every target checks the changes it planned ([`Target::check_repair`]), a
    /// last guard that a repair changes only what is Nakama's.
    ///
    /// # Errors
    ///
    /// As [`plan`](Self::plan) and [`apply`](Self::apply); [`InstallError::Unexpected`] when a
    /// target refuses a change. Nothing is written then.
    pub fn repair(&self) -> Result<Plan, InstallError> {
        self.repair_with(&[], &mut |_| Ok(()))
    }

    /// [`repair`](Self::repair), refusing to write again what `previous` (the last launch's
    /// repairs) already wrote, and calling `hook` before each rename, as [`apply_with`] does.
    ///
    /// [`apply_with`]: Self::apply_with
    fn repair_with(
        &self,
        previous: &[repairs::Written],
        hook: &mut dyn FnMut(&Path) -> io::Result<()>,
    ) -> Result<Plan, InstallError> {
        let plan = self.plan(Action::Repair)?;
        let unchanged = TargetMarker::default();
        for change in &plan.changes {
            for target in self
                .targets
                .iter()
                .filter(|t| change.targets.contains(&t.id()))
            {
                let (old, new) = plan
                    .markers
                    .iter()
                    .find(|update| update.target == target.id())
                    .map_or((&unchanged, &unchanged), |update| {
                        (&update.old, &update.new)
                    });
                target.check_repair(change, old, new)?;
            }
            if previous.contains(&repairs::Written::of(change)) {
                return Err(InstallError::Recurring {
                    path: change.path.clone(),
                });
            }
        }
        if !plan.is_empty() {
            self.apply_with(&plan, hook)?;
        }
        Ok(plan)
    }

    /// The launch check (PRD 05 FR-6, INS-4): verifies every target and, when one needs it,
    /// repairs Nakama's entries and the guard script, then records the files it changed in the
    /// repairs list. Entries the user removed stay removed (they are in the health's findings).
    ///
    /// Never writes when no target needs a repair, never writes a file that is not as Nakama
    /// left it ([`repair`](Self::repair)), and never makes the same repair as the last launch
    /// again: something keeps undoing it, so it is reported ([`InstallError::Recurring`]) instead
    /// of filling the backup and the repairs list. A file that changes between the plan and the
    /// write is planned again, up to a few times. Blocking: run it off the main thread.
    #[must_use]
    pub fn repair_on_launch(&self) -> LaunchRepair {
        self.repair_on_launch_with(&mut |_| Ok(()))
    }

    fn repair_on_launch_with(&self, hook: &mut dyn FnMut(&Path) -> io::Result<()>) -> LaunchRepair {
        let health = self.verify();
        if !health
            .targets
            .iter()
            .any(|t| t.state == TargetState::NeedsRepair)
        {
            if let Err(error) = self.repairs.record_launch(&[]) {
                tracing::warn!(%error, "could not update the repairs list");
            }
            return LaunchRepair {
                repaired: Vec::new(),
                error: None,
                health,
            };
        }
        let previous = self.repairs.last_launch().unwrap_or_default();
        let mut result = self.repair_with(&previous, hook);
        for _ in 1..LAUNCH_ATTEMPTS {
            if !matches!(result, Err(InstallError::Changed { .. })) {
                break;
            }
            result = self.repair_with(&previous, hook);
        }
        let (repaired, error) = match result {
            Ok(plan) => {
                let at = repairs::now_ms();
                let repaired: Vec<Repair> =
                    plan.changes.iter().map(|c| Repair::of(c, at)).collect();
                if let Err(error) = self.repairs.record_launch(&repaired) {
                    tracing::warn!(%error, "could not record the repairs");
                }
                (repaired, None)
            }
            Err(error) => (Vec::new(), Some(error)),
        };
        LaunchRepair {
            repaired,
            error,
            health: self.verify(),
        }
    }
}
