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

pub mod diff;
pub mod error;
pub mod files;
pub mod guard;
pub mod json_edit;
pub mod marker;
pub mod paths;
pub mod target;
pub mod targets;

#[cfg(test)]
mod tests;

use std::io;
use std::path::Path;

use serde::Serialize;

pub use diff::{DiffLine, DiffRow, FileDiff, LineKind};
pub use error::InstallError;
pub use guard::{GuardTarget, guard_script};
pub use marker::{FileMarker, MarkerStore, TargetMarker};
pub use paths::Paths;
pub use target::{
    Action, ChangeKind, Detection, FileChange, Finding, Purpose, Target, TargetId, TargetPlan,
};
pub use targets::claude_hooks::{ClaudeCodeVersion, ClaudeHooksTarget, HookForm, hook_form};

/// A plan for one integration: every file the action changes, in the order they are written.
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
    /// Whether a running agent's sessions are reporting. INS-4 fills this in (spec question Q40):
    /// a running Claude Code that sends no event for a while is "not reporting", which no file
    /// check can see.
    pub reporting: Reporting,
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

/// Whether sessions report (Q40, INS-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reporting {
    /// Not checked: INS-4 adds the check.
    NotChecked,
}

/// The targets one Connect applies together, and where their markers are stored.
pub struct Integration {
    pub name: &'static str,
    targets: Vec<Box<dyn Target>>,
    markers: MarkerStore,
}

impl std::fmt::Debug for Integration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<TargetId> = self.targets.iter().map(|t| t.id()).collect();
        f.debug_struct("Integration")
            .field("name", &self.name)
            .field("targets", &ids)
            .field("markers", &self.markers)
            .finish()
    }
}

impl Integration {
    /// An integration of `targets`, in the order Connect writes them (Disconnect goes in reverse).
    #[must_use]
    pub fn new(name: &'static str, targets: Vec<Box<dyn Target>>, markers: MarkerStore) -> Self {
        Self {
            name,
            targets,
            markers,
        }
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
    /// # Errors
    ///
    /// The first target's [`InstallError`]; a plan is all or nothing.
    pub fn plan(&self, action: Action) -> Result<Plan, InstallError> {
        let mut plan = Plan {
            action,
            changes: Vec::new(),
            findings: Vec::new(),
            markers: Vec::new(),
        };
        let mut targets: Vec<&dyn Target> = self.targets.iter().map(AsRef::as_ref).collect();
        if action == Action::Disconnect {
            targets.reverse();
        }
        for target in targets {
            let old = self.markers.load(target.id())?;
            let target_plan = target.plan(action, &old)?;
            plan.changes.extend(target_plan.changes);
            plan.findings.extend(target_plan.findings);
            plan.markers.push(MarkerUpdate {
                target: target.id(),
                old,
                new: target_plan.marker,
            });
        }
        Ok(plan)
    }

    /// Writes `plan`: each file backed up and written atomically, each target's marker stored.
    ///
    /// First every file is checked against what the plan read: if one changed since (the user or
    /// Claude Code wrote it), nothing is written and [`InstallError::Changed`] says to plan again
    /// and show the new preview (PRD 05 FR-1).
    ///
    /// A Connect or repair stores a target's marker before writing its files, so a crash in
    /// between still lets Disconnect undo the edits exactly; if a file write fails, the old marker
    /// is put back. A Disconnect stores the marker after. Targets are written in order (the guard
    /// script before the hooks that run it), so a failure halfway leaves the earlier targets
    /// applied and the rest untouched, each file whole.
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
        let marker_first = plan.action != Action::Disconnect;
        for update in &plan.markers {
            if marker_first && update.old != update.new {
                self.markers.save(update.target, &update.new)?;
            }
            for change in plan.changes.iter().filter(|c| c.target == update.target) {
                let after = change.after.as_deref().map(|a| (a.as_bytes(), change.mode));
                if let Err(error) = files::commit(&change.path, &change.snapshot, after, hook) {
                    if marker_first {
                        let _ = self.markers.save(update.target, &update.old);
                    }
                    return Err(error);
                }
            }
            if !marker_first && update.old != update.new {
                self.markers.save(update.target, &update.new)?;
            }
        }
        Ok(())
    }

    /// Checks every target against its marker: what a repair would change, and what the user
    /// removed (PRD 05 FR-6). Writes nothing.
    #[must_use]
    pub fn verify(&self) -> Health {
        let targets = self
            .targets
            .iter()
            .map(|target| {
                let (state, findings) = match self
                    .markers
                    .load(target.id())
                    .and_then(|marker| Ok((target.plan(Action::Repair, &marker)?, marker)))
                {
                    Err(error) => (
                        TargetState::Error {
                            message: error.to_string(),
                        },
                        Vec::new(),
                    ),
                    Ok((plan, marker)) => {
                        let state = if marker.is_empty() {
                            TargetState::NotConnected
                        } else if plan.changes.is_empty() {
                            TargetState::Connected
                        } else {
                            TargetState::NeedsRepair
                        };
                        (state, plan.findings)
                    }
                };
                TargetHealth {
                    target: target.id(),
                    state,
                    findings,
                }
            })
            .collect();
        Health {
            targets,
            reporting: Reporting::NotChecked,
        }
    }

    /// Plans and applies a repair (PRD 05 FR-6): Nakama's entries brought up to date, with
    /// backups, and entries the user removed left out. Returns the plan applied, whose changes are
    /// the repairs Settings lists and whose findings are the removed entries.
    ///
    /// # Errors
    ///
    /// As [`plan`](Self::plan) and [`apply`](Self::apply).
    pub fn repair(&self) -> Result<Plan, InstallError> {
        let plan = self.plan(Action::Repair)?;
        if !plan.is_empty() {
            self.apply(&plan)?;
        }
        Ok(plan)
    }
}
