//! Connecting Claude Code from the app (INS-3, PRD 05 FR-12..FR-16): the typed commands the
//! review screen calls, over the installer in `nakama_core::installer` (INS-2).
//!
//! # Preview, then confirm
//!
//! [`installer_preview`] plans Connect or Disconnect and keeps the [`Plan`] here, in the backend:
//! the webview gets a [`Review`] (the files, their diffs and an opaque `id`) and never sends a plan
//! back. A plan holds what the files were when it was made, which the webview never sees.
//! [`installer_confirm`] takes the `id`, plans again from the files as they are now, and applies
//! the kept plan only if nothing changed. If a file changed since the preview (the user or Claude
//! Code wrote it), nothing is written and the confirm answers with a new [`Review`] to show
//! instead (PRD 05 FR-1). Only the newest preview is kept: a new preview or a cancel drops it.
//!
//! # Paths
//!
//! The real layout is the user's home (`~/.claude`, honouring `CLAUDE_CONFIG_DIR`, `~/.nakama` and
//! the support directory). Debug builds read [`INSTALLER_HOME_ENV`]: when set, every path the
//! installer touches is inside that directory instead (the sandbox every agent and test must use).
//! A debug build without it uses the real home, as the maintainer decided, and every review then
//! carries a [`DevBuildWarning`]: it edits the real `~/.claude`, the hooks run the debug helper,
//! and the install records go where the released app keeps them. The helper the guard script runs is the `nakama` binary next to the app's own.
//!
//! # On launch
//!
//! [`spawn_launch_check`] runs [`Integration::repair_on_launch`] on a thread of its own, so the
//! app starts without waiting for it (INS-4): Nakama's own fields are repaired silently, with
//! backups, and recorded for Settings; anything else (an entry the user removed, a file not as
//! Nakama left it) is only reported, in the [`ConnectionStatus`] it announces. It holds the same
//! lock as a confirm, so a launch repair and a Connect never write at once, and
//! `installer_status` waits for it, so the first status the webview reads is the repaired one.
//!
//! # Managed settings
//!
//! While Claude Code's managed settings (or the user's `disableAllHooks`) keep hooks from running,
//! a Connect preview fails with [`InstallerErrorKind::HooksBlocked`] and writes nothing, and the
//! status lists the blocks (`blocked`), so a policy that arrives after Connect is flagged too
//! (INS-5, PRD 05 FR-7). The managed files are only read.
//!
//! # Claude Code's version
//!
//! The hooks follow the oldest Claude Code that reads `settings.json`, the terminal's or Claude
//! Desktop's bundled one (INS-8, Q45). It is read without starting a process
//! ([`ClaudeCodeVersions::detect`]: where the `claude` launchers lead, and the running agents'
//! executable paths), on the launch check and on each preview, and kept for the status and the
//! confirm, so a confirm applies the plan its preview showed. A launch after Claude Code updated
//! adds the hooks the new version has; one after a downgrade retires those it lacks.
//!
//! # Not reporting (Q40)
//!
//! A connected Claude Code whose new sessions send nothing (an invalid value elsewhere in its
//! `settings.json` stops every hook) is reported in the status's `reporting`, with a hint to run
//! `/doctor` (INS-9, [`nakama_core::installer::reporting`]). The status reads the running agents
//! and the ingest server's last batch ([`Activity`]) each time, and [`spawn_reporting_watch`]
//! announces it when it changes, so the sidebar and Home follow without a reload. Without a
//! running ingest server (no database, or a server that failed after it started), it is not
//! checked.
//!
//! # Not here yet
//!
//! - There is no restore from backup (INS-7c). When it comes, it must warn before restoring a
//!   backup that still holds Nakama's hooks.

pub mod menu;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use nakama_core::answered::Reminders;
use nakama_core::ingest::Activity;
use nakama_core::installer::claude_versions;
use nakama_core::installer::{
    Action, ChangeKind, ClaudeCodeVersions, ClaudeKind, ClaudeProcess, DiffLine, DiffRow,
    FileChange, Finding, HookBlock, InstallError, Integration, LineKind, Paths, Plan, Purpose,
    Reader, Reporting, ReportingInput, TargetState,
};
use nakama_schema::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

/// Environment variable that points the installer at a fake home, in debug builds only: Claude
/// Code's config directory, `~/.nakama` and the support directory are all taken inside it, and
/// `CLAUDE_CONFIG_DIR` is ignored. Release builds ignore it.
#[cfg(debug_assertions)]
pub const INSTALLER_HOME_ENV: &str = "NAKAMA_INSTALLER_HOME";

/// Environment variable that, in debug builds only, makes Connect also install the hooks a probe
/// capture needs that the plan leaves out (`1` to set; HKH-P1b): `PostToolBatch`, `PreCompact` and
/// `PostCompact`. Repair leaves them as they are with or without it; a Connect without it removes
/// them. Release builds ignore it.
#[cfg(debug_assertions)]
pub const PROBE_EXTRA_HOOKS_ENV: &str = "NAKAMA_PROBE_EXTRA_HOOKS";

/// Whether [`PROBE_EXTRA_HOOKS_ENV`]'s value turns the probe's extra hooks on: exactly `1`.
#[cfg(debug_assertions)]
fn probe_switch_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// The launch check's problem on a development build pointed at the real home, when something
/// needs a repair.
const DEV_BUILD_NO_REPAIR: &str = "This development build does not repair your real Claude Code \
     settings on launch. Connect from it to review the change.";

/// Unchanged lines shown around each change; longer runs fold ("9 unchanged lines").
const CONTEXT_LINES: usize = 3;

/// The fewest unchanged lines worth a fold: a shorter run takes no more room shown than folded.
const MIN_FOLD: usize = 3;

/// Which plan a review is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAction {
    Connect,
    Disconnect,
}

impl From<ReviewAction> for Action {
    fn from(action: ReviewAction) -> Self {
        match action {
            ReviewAction::Connect => Self::Connect,
            ReviewAction::Disconnect => Self::Disconnect,
        }
    }
}

/// Whether Claude Code is connected to Nakama.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// Nothing of Nakama's is installed.
    NotConnected,
    /// Nakama's entries and guard script are installed and current.
    Connected,
    /// Installed, but some entries are out of date or partly missing; the next launch repairs
    /// them (INS-4).
    NeedsRepair,
    /// The files could not be checked; `message` says why.
    Error,
}

/// The Claude Code integration's state, for Home, the app menu and (INS-7a) Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConnectionStatus {
    /// Whether Claude Code's config directory exists.
    pub installed: bool,
    pub state: ConnectionState,
    /// Why the state is `error`.
    pub message: Option<String>,
    /// Hook entries Nakama installed that the user removed. They stay removed until the next
    /// Connect (PRD 05 FR-6).
    pub removed: Vec<String>,
    /// What this launch's check did; `null` until it has run.
    pub launch: Option<LaunchCheck>,
    /// Things about the hooks worth knowing, in words: they run another Nakama build, this one
    /// runs from a place that goes away, or a managed settings file cannot be read.
    pub notices: Vec<String>,
    /// Why Claude Code would not run Nakama's hooks, connected or not: a managed policy or the
    /// user's own settings (PRD 05 FR-7). Empty when they run.
    pub blocked: Vec<HooksBlocked>,
    /// Whether a connected Claude Code's sessions report (Q40, INS-9).
    pub reporting: ReportingStatus,
    /// Which Claude Code the hooks are planned for; `null` when its version is unknown or too
    /// old (INS-8).
    pub planned_for: Option<PlannedFor>,
}

/// Which Claude Code a hook plan is for (INS-8, Q45): the oldest that reads the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PlannedFor {
    /// Its version, `2.1.331`.
    pub version: String,
    /// Where it was read, in words: `Claude Desktop`, the launcher with `~` (`~/.local/bin/claude`),
    /// or `a running claude`.
    pub source: String,
}

impl PlannedFor {
    fn new(reader: &Reader, home: &Path) -> Self {
        let source = match (&reader.launcher, reader.kind) {
            (_, ClaudeKind::Desktop) => "Claude Desktop".to_owned(),
            (Some(launcher), ClaudeKind::Terminal) => display_path(launcher, home),
            (None, ClaudeKind::Terminal) => "a running claude".to_owned(),
        };
        Self {
            version: reader.version.to_string(),
            source,
        }
    }

    /// "Claude Code 2.1.331 (Claude Desktop)".
    fn describe(&self) -> String {
        format!("Claude Code {} ({})", self.version, self.source)
    }
}

/// Whether Claude Code's sessions reach Nakama.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ReportingState {
    /// Nothing to judge: not connected, no Claude Code running, or none started long enough ago.
    NotChecked,
    /// A new Claude Code session reported.
    Reporting,
    /// Claude Code sessions have run for minutes and sent nothing: Claude Code may be ignoring its
    /// hooks. `message` says what to check.
    NotReporting,
}

/// Whether a connected Claude Code reports, and what to do when it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReportingStatus {
    pub state: ReportingState,
    /// For `not_reporting`: what happened and the `/doctor` hint, in words.
    pub message: Option<String>,
}

impl ReportingStatus {
    const NOT_CHECKED: Self = Self {
        state: ReportingState::NotChecked,
        message: None,
    };

    fn new(reporting: Reporting, now: Timestamp) -> Self {
        match reporting {
            Reporting::NotChecked => Self::NOT_CHECKED,
            Reporting::Reporting => Self {
                state: ReportingState::Reporting,
                message: None,
            },
            Reporting::NotReporting { since } => {
                let minutes = now.as_micros().saturating_sub(since.as_micros()) / 60_000_000;
                let message = [
                    format!(
                        "Claude Code is running, but Nakama has heard nothing from its new \
                         sessions for {minutes} minutes."
                    ),
                    "If they should be reporting, Claude Code may be ignoring its hooks: an \
                     invalid value in its settings, or disableAllHooks in a project’s \
                     .claude/settings.json or .claude/settings.local.json, turns them off. Run \
                     /doctor in Claude Code to check."
                        .to_owned(),
                ]
                .join(" ");
                Self {
                    state: ReportingState::NotReporting,
                    message: Some(message),
                }
            }
        }
    }
}

/// What keeps Claude Code from running hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum HooksBlockedReason {
    /// A policy sets `allowManagedHooksOnly`: only the organization's hooks run.
    ManagedHooksOnly,
    /// A policy sets `disableAllHooks`.
    DisabledByPolicy,
    /// A policy sets `strictPluginOnlyCustomization` to cover hooks.
    PluginOnly,
    /// The user's `settings.json` sets `disableAllHooks`.
    DisabledByUser,
}

/// One reason Claude Code would not run Nakama's hooks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct HooksBlocked {
    pub reason: HooksBlockedReason,
    /// The file that sets it, with `~`.
    pub source: String,
    /// The reason in words, naming the file.
    pub message: String,
}

impl HooksBlocked {
    fn new(block: &HookBlock, home: &Path) -> Self {
        let reason = match block {
            HookBlock::ManagedHooksOnly { .. } => HooksBlockedReason::ManagedHooksOnly,
            HookBlock::DisabledByPolicy { .. } => HooksBlockedReason::DisabledByPolicy,
            HookBlock::PluginOnly { .. } => HooksBlockedReason::PluginOnly,
            HookBlock::DisabledByUser { .. } => HooksBlockedReason::DisabledByUser,
        };
        let source = display_path(block.source(), home);
        let message = format!("{block}.").replace(&block.source().display().to_string(), &source);
        Self {
            reason,
            source,
            message,
        }
    }
}

/// What the launch check did (INS-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LaunchCheck {
    /// The files it repaired, with `~`. Each was backed up first, and is in the repairs list.
    pub repaired: Vec<String>,
    /// Why it repaired nothing although something needed it (a file not as Nakama left it, say),
    /// with `~`. A Connect, reviewed by the user, is then the way to fix it.
    pub problem: Option<String>,
}

/// What a file is for, as the review screen lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FilePurpose {
    /// Claude Code's hook entries in `settings.json`.
    Hooks,
    /// The guard script the hooks run, `~/.nakama/bin/nakama-hook`.
    GuardScript,
}

/// Whether a file is created, changed or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeKind {
    Create,
    Modify,
    Delete,
}

/// Whether a diff line is unchanged, added or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LineChange {
    Unchanged,
    Added,
    Removed,
}

/// One line of a diff, without its line ending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReviewLine {
    pub kind: LineChange,
    /// 1-based line number before; `null` for an added line.
    pub old_line: Option<u32>,
    /// 1-based line number after; `null` for a removed line.
    pub new_line: Option<u32>,
    pub text: String,
}

/// A row of a file's diff: a line, or a fold of unchanged lines (with the lines, so the screen
/// can unfold them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ReviewRow {
    Line { line: ReviewLine },
    Folded { lines: Vec<ReviewLine> },
}

/// One file a plan changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ReviewFile {
    /// The path, with the home directory written as `~`.
    pub path: String,
    /// What the file is for, per target.
    pub purposes: Vec<FilePurpose>,
    pub kind: FileChangeKind,
    /// Where the file is copied before it is written, with `~`; `null` for a new file and for
    /// Nakama's own file when it is removed.
    pub backup: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// The diff, with unchanged lines far from a change folded.
    pub rows: Vec<ReviewRow>,
}

/// Something the plan found besides file changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ReviewFinding {
    /// The user removed one of Nakama's hook entries; Connect adds it back.
    RemovedByUser { entry: String },
    /// One of Nakama's hook handlers sits in a hook group of the user's own and stays there.
    InUserGroup { entry: String },
}

/// Shown on a development build that edits the real home (no [`INSTALLER_HOME_ENV`]): what a
/// Connect or Disconnect from it touches. Paths are written with `~`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DevBuildWarning {
    /// The real Claude Code settings file it edits.
    pub settings: String,
    /// The debug helper the hooks run (in `target/debug`).
    pub helper: String,
    /// Where Nakama's install records (markers) go: the support directory the released app uses.
    pub records: String,
}

/// Shown on a Connect review from a development build started with [`PROBE_EXTRA_HOOKS_ENV`]:
/// the extra hooks it also installs for a probe capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ProbeHooksNote {
    /// The variable that turned them on.
    pub variable: String,
    /// The extra hook events, in install order.
    pub events: Vec<String>,
}

/// A preview for the review screen. Confirm it with its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Review {
    /// Opaque: names the plan kept in the backend.
    pub id: String,
    pub action: ReviewAction,
    /// The integration's name, `Claude Code`.
    pub integration: String,
    /// Whether Claude Code's config directory exists.
    pub installed: bool,
    pub files: Vec<ReviewFile>,
    /// Added and removed lines over every file.
    pub added: u32,
    pub removed: u32,
    pub findings: Vec<ReviewFinding>,
    /// Whether confirming would write nothing at all. A plan with no file change can still update
    /// Nakama's install markers (its entries are in the files but unrecorded, or recorded but gone
    /// from the files); such a plan is not empty and must still be confirmed.
    pub empty: bool,
    /// Set on a development build pointed at the real home; `null` otherwise.
    pub dev_warning: Option<DevBuildWarning>,
    /// Set on a Connect from a development build with the probe's extra hooks; `null` otherwise.
    pub probe_hooks: Option<ProbeHooksNote>,
    /// Which Claude Code a Connect's hooks are for; `null` when its version is unknown or too old
    /// (the hooks every supported version has), and on a Disconnect.
    pub planned_for: Option<PlannedFor>,
}

/// What a confirm did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum ConfirmOutcome {
    /// The plan was written.
    Applied { status: ConnectionStatus },
    /// A file changed since the preview, so nothing was written: show this review instead.
    Changed { review: Review },
}

/// Why an installer command failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InstallerErrorKind {
    /// A file has comments or trailing commas (spec question Q37).
    NotStrictJson,
    InvalidJson,
    NotUtf8,
    /// A value Nakama edits has an unexpected shape.
    UnexpectedShape,
    NotAFile,
    DanglingSymlink,
    /// An install marker cannot be read.
    Marker,
    /// A file is not as Nakama left it, so a repair would change more than Nakama's entries.
    Unexpected,
    /// Claude Code's managed settings, or the user's own, keep hooks from running: Connect would
    /// write entries that never run, so it writes nothing (PRD 05 FR-7).
    HooksBlocked,
    /// Nakama runs from a disk image or an App Translocation copy: Connect would point the hooks
    /// at a helper that disappears, so it writes nothing until Nakama is in Applications.
    TemporaryLocation,
    Io,
    /// The preview is no longer kept (a newer preview or a cancel replaced it): preview again.
    Expired,
    /// The home directory is unknown, so there is nothing to connect.
    Unavailable,
    Other,
}

/// An installer command's error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InstallerError {
    pub kind: InstallerErrorKind,
    /// What went wrong, in words, naming the file.
    pub message: String,
    /// The file it is about, with `~`.
    pub path: Option<String>,
}

impl InstallerError {
    fn new(kind: InstallerErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
        }
    }

    fn unavailable() -> Self {
        Self::new(
            InstallerErrorKind::Unavailable,
            "Nakama could not find your home folder, so it cannot connect Claude Code.",
        )
    }

    fn from_install(error: &InstallError, home: &Path) -> Self {
        let kind = match error {
            InstallError::NotStrictJson { .. } => InstallerErrorKind::NotStrictJson,
            InstallError::InvalidJson { .. } => InstallerErrorKind::InvalidJson,
            InstallError::NotUtf8 { .. } => InstallerErrorKind::NotUtf8,
            InstallError::UnexpectedShape { .. } => InstallerErrorKind::UnexpectedShape,
            InstallError::NotAFile { .. } => InstallerErrorKind::NotAFile,
            InstallError::DanglingSymlink { .. } => InstallerErrorKind::DanglingSymlink,
            InstallError::Marker { .. } => InstallerErrorKind::Marker,
            InstallError::Unexpected { .. } => InstallerErrorKind::Unexpected,
            InstallError::HooksBlocked { .. } => InstallerErrorKind::HooksBlocked,
            InstallError::TemporaryLocation { .. } => InstallerErrorKind::TemporaryLocation,
            InstallError::Io { .. } => InstallerErrorKind::Io,
            _ => InstallerErrorKind::Other,
        };
        let path = display_path(error.path(), home);
        let message = match error {
            // Each block names its own file.
            InstallError::HooksBlocked { blocks, .. } => {
                let mut words: Vec<String> = blocks
                    .iter()
                    .map(|block| HooksBlocked::new(block, home).message)
                    .collect();
                words.push("Nakama’s hooks would not run, so nothing was connected.".to_owned());
                words.join(" ")
            }
            _ => error
                .to_string()
                .replace(&error.path().display().to_string(), &path),
        };
        Self {
            kind,
            message,
            path: Some(path),
        }
    }
}

/// The plan kept between a preview and its confirm.
#[derive(Debug)]
struct Pending {
    id: String,
    action: ReviewAction,
    plan: Plan,
}

/// The installer as the app runs it: where it writes, and the plan awaiting confirmation.
#[derive(Debug)]
pub struct Installer {
    /// The home directory paths are shown relative to.
    home: PathBuf,
    paths: Paths,
    /// The Claude Code versions read at the last launch check or preview.
    versions: Mutex<ClaudeCodeVersions>,
    /// Lists the running Claude Code processes, for their versions and whether they report: the
    /// process table in the app, nothing in tests.
    processes: Source<Vec<ClaudeProcess>>,
    /// The time: the system clock in the app, a fake one in tests.
    clock: Source<Timestamp>,
    /// When the ingest server last received a batch; `None` without a server, and then, as once
    /// the server has stopped, whether sessions report is not checked.
    activity: Option<Activity>,
    /// Whether permission prompts are reminded, which the ingest server reads (HKH-9): set from
    /// every status check. `None` without a server.
    reminders: Option<Reminders>,
    /// Since when every new Claude Code session should report: the app's start, or the last time
    /// Nakama wrote the hooks (a Connect or a launch repair), whichever is later.
    since: Mutex<Timestamp>,
    /// What [`reporting_changed`](Self::reporting_changed) last saw.
    reported: Mutex<ReportingStatus>,
    /// The kept preview. Held throughout every write (a confirm, the launch repair), so writes
    /// never interleave.
    pending: Mutex<Option<Pending>>,
    /// What the launch check did, once it has run.
    launch: Mutex<Option<LaunchCheck>>,
    next_id: AtomicU64,
    /// A development build editing the real home: every review carries a [`DevBuildWarning`].
    dev_build: bool,
    /// A development build started with [`PROBE_EXTRA_HOOKS_ENV`]: Connect also installs the
    /// probe's extra hooks. Development builds only.
    #[cfg(debug_assertions)]
    probe_extra_hooks: bool,
}

impl Installer {
    /// An installer for `paths`, showing paths under `home` as `~/…`.
    #[must_use]
    pub fn new(home: PathBuf, paths: Paths) -> Self {
        Self {
            home,
            paths,
            versions: Mutex::new(ClaudeCodeVersions::default()),
            processes: Source::new(Vec::new),
            clock: Source::new(Timestamp::now),
            activity: None,
            reminders: None,
            since: Mutex::new(Timestamp::now()),
            reported: Mutex::new(ReportingStatus::NOT_CHECKED),
            pending: Mutex::new(None),
            launch: Mutex::new(None),
            next_id: AtomicU64::new(1),
            dev_build: false,
            #[cfg(debug_assertions)]
            probe_extra_hooks: false,
        }
    }

    /// Reads the running Claude Code processes with `processes`: their versions count (INS-8),
    /// and whether they report (INS-9).
    #[must_use]
    pub fn with_processes(
        mut self,
        processes: impl Fn() -> Vec<ClaudeProcess> + Send + Sync + 'static,
    ) -> Self {
        self.processes = Source::new(processes);
        self
    }

    /// Reads the time from `clock`, from now on: the app's start is its current answer. For
    /// tests.
    #[cfg(test)]
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> Timestamp + Send + Sync + 'static) -> Self {
        self.since = Mutex::new(clock());
        self.clock = Source::new(clock);
        self
    }

    /// Checks whether Claude Code's sessions report against the ingest server's `activity`
    /// (Q40). Without it, or once the server has stopped, that is not checked.
    #[must_use]
    pub fn with_activity(mut self, activity: Activity) -> Self {
        self.activity = Some(activity);
        self
    }

    /// Tells the ingest server, through `reminders`, whether permission prompts are reminded,
    /// on every status check ([`nakama_core::installer::Health::reminds_permissions`]), so it answers a prompt with no
    /// reminder only while Nakama's `Notification` hook is installed and runs (HKH-9).
    #[must_use]
    pub fn with_reminders(mut self, reminders: Reminders) -> Self {
        self.reminders = Some(reminders);
        self
    }

    /// Nakama just wrote the hooks: only sessions that start from now on are expected to report.
    fn hooks_written(&self) {
        *self.since.lock().unwrap_or_else(PoisonError::into_inner) = (self.clock.0)();
    }

    /// Reads the Claude Code versions again, for the next plans. Cheap: no process is started.
    pub fn refresh_versions(&self) -> ClaudeCodeVersions {
        let versions = ClaudeCodeVersions::detect(&self.paths, &(self.processes.0)());
        let mut kept = self.versions.lock().unwrap_or_else(PoisonError::into_inner);
        if *kept != versions {
            tracing::info!(?versions, "Claude Code versions");
            kept.clone_from(&versions);
        }
        versions
    }

    fn versions(&self) -> ClaudeCodeVersions {
        self.versions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Which Claude Code the hook plan is for (INS-8): the oldest that reads the settings, with
    /// where its version was read. `None` when the version is unknown or too old.
    fn planned_for(&self) -> Option<PlannedFor> {
        let versions = self.versions();
        versions.planned()?;
        versions
            .oldest()
            .map(|reader| PlannedFor::new(reader, &self.home))
    }

    /// Makes Connect also install the probe's extra hooks (HKH-P1b). Development builds only.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn with_probe_extra_hooks(mut self, on: bool) -> Self {
        self.probe_extra_hooks = on;
        self
    }

    /// What a Connect review says about the probe's extra hooks; `None` without them.
    #[cfg_attr(not(debug_assertions), allow(clippy::unused_self))]
    fn probe_hooks(&self, action: ReviewAction) -> Option<ProbeHooksNote> {
        #[cfg(debug_assertions)]
        if self.probe_extra_hooks && action == ReviewAction::Connect {
            use nakama_core::installer::targets::claude_hooks::PROBE_EXTRA_EVENTS;
            return Some(ProbeHooksNote {
                variable: PROBE_EXTRA_HOOKS_ENV.to_owned(),
                events: PROBE_EXTRA_EVENTS.iter().map(|&e| e.to_owned()).collect(),
            });
        }
        let _ = action;
        None
    }

    /// Marks this installer as a development build editing the real home, so every review warns
    /// about it ([`DevBuildWarning`]).
    #[must_use]
    pub fn warning_dev_build(mut self, dev_build: bool) -> Self {
        self.dev_build = dev_build;
        self
    }

    /// What a development build pointed at the real home touches; `None` on any other build.
    fn dev_warning(&self) -> Option<DevBuildWarning> {
        self.dev_build.then(|| DevBuildWarning {
            settings: display_path(&self.paths.claude_settings(), &self.home),
            helper: display_path(&self.paths.helper, &self.home),
            records: display_path(&self.paths.markers_dir(), &self.home),
        })
    }

    /// The installer for the real home, or, in debug builds, for [`INSTALLER_HOME_ENV`]'s fake
    /// one. `None` when the home directory is unknown.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let helper = helper_path();
        #[cfg(debug_assertions)]
        let probe = probe_switch_on(std::env::var_os(PROBE_EXTRA_HOOKS_ENV).as_deref());
        #[cfg(debug_assertions)]
        if probe {
            tracing::warn!(
                "{PROBE_EXTRA_HOOKS_ENV} is set: Connect also installs the probe's extra hooks"
            );
        }
        #[cfg(debug_assertions)]
        if let Some(home) = std::env::var_os(INSTALLER_HOME_ENV).filter(|home| !home.is_empty()) {
            let home = PathBuf::from(home);
            tracing::info!(home = %home.display(), "installer uses a fake home");
            let paths = Paths::for_home(&home, helper);
            return Some(
                Self::new(home, paths)
                    .with_processes(claude_versions::running)
                    .with_probe_extra_hooks(probe),
            );
        }
        let home = std::env::home_dir()?;
        let paths = Paths::from_env(helper)?;
        // A development build without the sandbox edits the real home, as the maintainer decided:
        // it works, but every review says so.
        let dev_build = cfg!(debug_assertions);
        if dev_build {
            tracing::warn!(
                "development build: Connect and Disconnect edit the real home; set \
                 NAKAMA_INSTALLER_HOME to a test folder to use a sandbox"
            );
        }
        let installer = Self::new(home, paths)
            .with_processes(claude_versions::running)
            .warning_dev_build(dev_build);
        #[cfg(debug_assertions)]
        let installer = installer.with_probe_extra_hooks(probe);
        Some(installer)
    }

    fn integration(&self) -> Integration {
        let version = self.versions().planned();
        #[cfg(debug_assertions)]
        if self.probe_extra_hooks {
            return Integration::claude_code_with_probe_hooks(&self.paths, version, true);
        }
        Integration::claude_code(&self.paths, version)
    }

    /// The launch check: repairs what is Nakama's, records it, and returns the new status
    /// (INS-4). Waits for a confirm in progress, and makes [`settled_status`](Self::settled_status)
    /// wait for it. Blocking: [`spawn_launch_check`] runs it off the main thread.
    pub fn check_on_launch(&self) -> ConnectionStatus {
        let _writes = self.lock();
        // Claude Code may have updated since the last launch: plan for the versions now.
        self.refresh_versions();
        let integration = self.integration();
        let check = if self.dev_build {
            // A development build on the real home writes nothing on its own: the user moves the
            // hooks to it through Connect, which warns about the real home.
            let health = integration.verify();
            let needs = health
                .targets
                .iter()
                .any(|t| t.state == TargetState::NeedsRepair);
            LaunchCheck {
                repaired: Vec::new(),
                problem: needs.then(|| DEV_BUILD_NO_REPAIR.to_owned()),
            }
        } else {
            let launch = integration.repair_on_launch();
            if let Some(error) = &launch.error {
                tracing::warn!(%error, "the launch check did not repair Claude Code's integration");
            }
            LaunchCheck {
                repaired: launch
                    .repaired
                    .iter()
                    .map(|repair| display_path(&repair.path, &self.home))
                    .collect(),
                problem: launch.error.map(|error| launch_problem(error, &self.home)),
            }
        };
        if !check.repaired.is_empty() {
            tracing::info!(files = ?check.repaired, "repaired Claude Code's integration");
            self.hooks_written();
        }
        *self.launch.lock().unwrap_or_else(PoisonError::into_inner) = Some(check);
        self.status()
    }

    /// [`status`](Self::status), once no write is in progress: after the launch check, if it is
    /// running. What `installer_status` answers.
    #[must_use]
    pub fn settled_status(&self) -> ConnectionStatus {
        let _writes = self.lock();
        self.status()
    }

    /// Whether Claude Code is connected. Reads the files; writes nothing.
    #[must_use]
    pub fn status(&self) -> ConnectionStatus {
        let integration = self.integration();
        let installed = integration.detect().installed;
        let now = (self.clock.0)();
        let health = integration.verify();
        if let Some(reminders) = &self.reminders {
            reminders.set(health.reminds_permissions());
        }
        // A server that stopped (it failed after it started) hears nothing: every new session
        // would read as not reporting, so whether they report is not checked.
        let health = match self
            .activity
            .as_ref()
            .filter(|activity| !activity.stopped())
        {
            Some(activity) => health.with_reporting(&ReportingInput {
                now,
                since: *self.since.lock().unwrap_or_else(PoisonError::into_inner),
                last_batch: activity.last_batch(),
                processes: &(self.processes.0)(),
            }),
            None => health,
        };
        let removed = health
            .targets
            .iter()
            .flat_map(|t| &t.findings)
            .filter_map(|finding| match finding {
                Finding::RemovedByUser { entry, .. } => Some(entry.clone()),
                _ => None,
            })
            .collect();
        let notices = health
            .targets
            .iter()
            .flat_map(|t| &t.findings)
            .filter_map(|finding| match finding {
                Finding::OtherHelper { helper, .. } => Some(format!(
                    "Claude Code’s hooks run another Nakama build, {}. Connect from this one to \
                     use it instead.",
                    display_path(helper, &self.home)
                )),
                Finding::TemporaryLocation { helper, .. } => Some(format!(
                    "Nakama is running from {}, which goes away (a disk image, or a copy macOS \
                     made). Move Nakama to Applications and open it from there.",
                    display_path(helper, &self.home)
                )),
                _ => None,
            })
            .chain(self.version_notices(&health.targets))
            .chain(health.unreadable_policy.iter().map(|(path, why)| {
                format!(
                    "Claude Code cannot read its managed settings in {} ({why}), so it does not \
                     start until the file is fixed.",
                    display_path(path, &self.home)
                )
            }))
            .collect();
        let mut state = ConnectionState::Connected;
        let mut message = None;
        let not_connected = health
            .targets
            .iter()
            .filter(|t| t.state == TargetState::NotConnected)
            .count();
        for target in &health.targets {
            match &target.state {
                TargetState::Error { message: m } => {
                    state = ConnectionState::Error;
                    message = Some(m.replace(&self.home.display().to_string(), "~"));
                    break;
                }
                TargetState::NeedsRepair => state = ConnectionState::NeedsRepair,
                TargetState::NotConnected | TargetState::Connected => {}
            }
        }
        if state != ConnectionState::Error && not_connected > 0 {
            // Every target unrecorded is not connected; some of them is a partial install, which
            // a repair or a new Connect completes.
            state = if not_connected == health.targets.len() {
                ConnectionState::NotConnected
            } else {
                ConnectionState::NeedsRepair
            };
        }
        let blocked = health
            .hooks_blocked
            .iter()
            .map(|block| HooksBlocked::new(block, &self.home))
            .collect();
        ConnectionStatus {
            installed,
            state,
            message,
            removed,
            notices,
            blocked,
            reporting: ReportingStatus::new(health.reporting, now),
            planned_for: self.planned_for(),
            launch: self
                .launch
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }
    }

    /// Plans `action` and keeps the plan for [`confirm`](Self::confirm), replacing any earlier
    /// preview. Writes nothing.
    ///
    /// # Errors
    ///
    /// The plan's error (a file that is not strict JSON, say).
    pub fn preview(&self, action: ReviewAction) -> Result<Review, InstallerError> {
        self.refresh_versions();
        let plan = self.plan(action)?;
        let mut pending = self.lock();
        Ok(self.keep(&mut pending, action, plan))
    }

    /// Drops the kept preview if it is `id`'s.
    pub fn cancel(&self, id: &str) {
        let mut pending = self.lock();
        if pending.as_ref().is_some_and(|p| p.id == id) {
            *pending = None;
        }
    }

    /// Applies the preview `id`, if the files are still as it read them. Otherwise writes nothing
    /// and returns a new preview, which replaces the old one.
    ///
    /// # Errors
    ///
    /// [`InstallerErrorKind::Expired`] when `id` is not the kept preview; a plan or write error
    /// otherwise.
    pub fn confirm(&self, id: &str) -> Result<ConfirmOutcome, InstallerError> {
        // Held throughout, so two confirms never apply one plan twice.
        let mut slot = self.lock();
        let Some(kept) = slot.take_if(|p| p.id == id) else {
            return Err(InstallerError::new(
                InstallerErrorKind::Expired,
                "This preview is out of date. Open the review again.",
            ));
        };
        let integration = self.integration();
        let fresh = integration
            .plan(kept.action.into())
            .map_err(|e| InstallerError::from_install(&e, &self.home))?;
        if fresh != kept.plan {
            let review = self.keep(&mut slot, kept.action, fresh);
            return Ok(ConfirmOutcome::Changed { review });
        }
        match integration.apply(&kept.plan) {
            Ok(()) => {
                self.hooks_written();
                Ok(ConfirmOutcome::Applied {
                    status: self.status(),
                })
            }
            // Written between the re-plan and the write: plan once more and show that.
            Err(InstallError::Changed { .. }) => {
                let fresh = integration
                    .plan(kept.action.into())
                    .map_err(|e| InstallerError::from_install(&e, &self.home))?;
                let review = self.keep(&mut slot, kept.action, fresh);
                Ok(ConfirmOutcome::Changed { review })
            }
            Err(error) => Err(InstallerError::from_install(&error, &self.home)),
        }
    }

    /// The status to announce after a confirm that returned `result`: the new one after anything
    /// that may have written, `None` when nothing was (a changed file, an expired preview).
    ///
    /// A write that failed halfway (the guard script written, `settings.json` not) still changed
    /// the state, so a failure reads it again.
    #[must_use]
    pub fn status_after(
        &self,
        result: &Result<ConfirmOutcome, InstallerError>,
    ) -> Option<ConnectionStatus> {
        match result {
            Ok(ConfirmOutcome::Applied { status }) => Some(status.clone()),
            Ok(ConfirmOutcome::Changed { .. }) => None,
            Err(error) if error.kind == InstallerErrorKind::Expired => None,
            Err(_) => Some(self.status()),
        }
    }

    /// The status, when whether sessions report changed since the last call: what
    /// [`spawn_reporting_watch`] announces. `None` when it did not.
    pub fn reporting_changed(&self) -> Option<ConnectionStatus> {
        let status = self.settled_status();
        let mut seen = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
        // The minutes in the message grow; only the state is news.
        (seen.state != status.reporting.state).then(|| {
            seen.clone_from(&status.reporting);
            status
        })
    }

    /// What the status says about Claude Code's versions (INS-8): a reader too old to plan for,
    /// hooks Nakama took out for an older reader, and changes that wait for a reviewed Connect.
    fn version_notices(&self, targets: &[nakama_core::installer::TargetHealth]) -> Vec<String> {
        let versions = self.versions();
        let named = |reader: &Reader| PlannedFor::new(reader, &self.home).describe();
        let mut notices = Vec::new();
        if let Some(reader) = versions.unsupported() {
            notices.push(format!(
                "{} is older than Claude Code {}, the oldest Nakama plans its hooks for, so Nakama \
                 leaves them as they are. Update it to get every hook.",
                named(reader),
                nakama_core::installer::targets::claude_hooks::OLDEST_SUPPORTED,
            ));
        }
        let findings = || targets.iter().flat_map(|t| &t.findings);
        let entries = |pick: fn(&Finding) -> Option<&String>| -> Vec<String> {
            findings().filter_map(pick).cloned().collect()
        };
        let oldest = versions
            .oldest()
            .map_or_else(|| "Claude Code".to_owned(), named);
        let retired = entries(|f| match f {
            Finding::Retired { entry, .. } => Some(entry),
            _ => None,
        });
        if !retired.is_empty() {
            notices.push(format!(
                "Nakama took out its {} hook{}: {oldest} does not have {}. Connect puts {} back \
                 once every Claude Code here does.",
                retired.join(", "),
                if retired.len() == 1 { "" } else { "s" },
                if retired.len() == 1 { "it" } else { "them" },
                if retired.len() == 1 { "it" } else { "them" },
            ));
        }
        let available = entries(|f| match f {
            Finding::Available { entry, .. } => Some(entry),
            _ => None,
        });
        if !available.is_empty() {
            notices.push(format!(
                "{oldest} has hooks Nakama can add: {}. Review the connection to add them.",
                available.join(", ")
            ));
        }
        if findings().any(|f| matches!(f, Finding::NewForm { .. })) {
            notices.push(format!(
                "{oldest} can run Nakama’s hooks without a shell. Review the connection to \
                 switch them."
            ));
        }
        if findings().any(|f| matches!(f, Finding::NoHooks { .. })) {
            notices.push(format!(
                "None of Nakama’s hooks are left in {}, so no session reports. Connect puts them \
                 back; Disconnect forgets them.",
                display_path(&self.paths.claude_settings(), &self.home)
            ));
        }
        notices
    }

    fn plan(&self, action: ReviewAction) -> Result<Plan, InstallerError> {
        self.integration()
            .plan(action.into())
            .map_err(|e| InstallerError::from_install(&e, &self.home))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, slot: &mut Option<Pending>, action: ReviewAction, plan: Plan) -> Review {
        let id = format!(
            "{action:?}-{}",
            self.next_id.fetch_add(1, Ordering::Relaxed)
        )
        .to_lowercase();
        let mut review = review(&id, action, &plan, &self.home, self.installed());
        review.dev_warning = self.dev_warning();
        review.probe_hooks = self.probe_hooks(action);
        if action == ReviewAction::Connect {
            review.planned_for = self.planned_for();
        }
        *slot = Some(Pending { id, action, plan });
        review
    }

    fn installed(&self) -> bool {
        self.integration().detect().installed
    }
}

/// Why the launch check repaired nothing, in words, with `~`.
fn launch_problem(error: InstallError, home: &Path) -> String {
    match error {
        InstallError::Changed { path } => format!(
            "{} kept changing while Nakama repaired it, so nothing was written. The next launch \
             tries again.",
            display_path(&path, home)
        ),
        error => format!("{error}.").replace(&home.display().to_string(), "~"),
    }
}

/// Starts the launch check on a thread of its own and returns at once: app startup never waits
/// for it (INS-4). `done` gets the status it ends with (the app announces it).
///
/// # Errors
///
/// The thread could not be started.
pub fn spawn_launch_check(
    installer: Arc<Installer>,
    done: impl FnOnce(ConnectionStatus) + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("installer-launch-check".to_owned())
        .spawn(move || done(installer.check_on_launch()))
}

/// Starts the installer's background checks, each on a thread of its own so startup never waits:
/// the launch check (INS-4), which announces the state it ends with, and the reporting watch
/// (INS-9), which announces when whether sessions report changes.
pub fn start_checks<R: Runtime>(app: &AppHandle<R>, installer: &Arc<Installer>) {
    let handle = app.clone();
    let check = spawn_launch_check(Arc::clone(installer), move |status| {
        announce(&handle, status);
    });
    if let Err(error) = check {
        // Without its thread, read the state here once (no repair), so the menu does not stay on
        // Connect.
        tracing::warn!(%error, "could not start the installer's launch check");
        menu::update(app, installer.status().state);
    }
    let handle = app.clone();
    let watch = spawn_reporting_watch(Arc::clone(installer), move |status| {
        announce(&handle, status);
    });
    if let Err(error) = watch {
        tracing::warn!(%error, "could not start the installer's reporting check");
    }
}

/// How often [`spawn_reporting_watch`] checks whether Claude Code's sessions report.
pub const REPORTING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

/// Starts a thread that checks every [`REPORTING_INTERVAL`] whether Claude Code's sessions report
/// (Q40, INS-9), and calls `changed` with the status when that changes. It runs for the app's
/// life; the check reads the process table and the ingest server's last batch, no file but the
/// ones the status always reads.
///
/// # Errors
///
/// The thread could not be started.
pub fn spawn_reporting_watch(
    installer: Arc<Installer>,
    changed: impl Fn(ConnectionStatus) + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("installer-reporting".to_owned())
        .spawn(move || {
            loop {
                std::thread::sleep(REPORTING_INTERVAL);
                if let Some(status) = installer.reporting_changed() {
                    changed(status);
                }
            }
        })
}

/// Something the installer reads on demand: the clock, the process table. A function, so tests
/// give fakes.
struct Source<T>(Arc<dyn Fn() -> T + Send + Sync>);

impl<T> Source<T> {
    fn new(read: impl Fn() -> T + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }
}

impl<T> std::fmt::Debug for Source<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Source")
    }
}

/// The helper binary the guard script runs: `nakama`, next to the app's own binary
/// (`Nakama.app/Contents/MacOS/`; `target/debug/` in development). Packaging (PKG) puts it there.
fn helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("nakama")))
        .unwrap_or_else(|| PathBuf::from("/Applications/Nakama.app/Contents/MacOS/nakama"))
}

/// `path` with `home` written as `~`.
fn display_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn review_line(line: &DiffLine) -> ReviewLine {
    ReviewLine {
        kind: match line.kind {
            LineKind::Unchanged => LineChange::Unchanged,
            LineKind::Added => LineChange::Added,
            LineKind::Removed => LineChange::Removed,
        },
        old_line: line.old_line.map(count),
        new_line: line.new_line.map(count),
        text: line.text.trim_end_matches(['\n', '\r']).to_owned(),
    }
}

fn review_file(change: &FileChange, home: &Path) -> ReviewFile {
    let diff = change.diff();
    let mut next = 0;
    let rows = diff
        .folded(CONTEXT_LINES)
        .into_iter()
        .flat_map(|row| match row {
            DiffRow::Line(line) => {
                next += 1;
                vec![ReviewRow::Line {
                    line: review_line(&line),
                }]
            }
            DiffRow::Folded { count, .. } => {
                let lines = diff.lines[next..next + count]
                    .iter()
                    .map(review_line)
                    .collect();
                next += count;
                vec![ReviewRow::Folded { lines }]
            }
        })
        .flat_map(|row| match row {
            ReviewRow::Folded { lines } if lines.len() < MIN_FOLD => lines
                .into_iter()
                .map(|line| ReviewRow::Line { line })
                .collect(),
            row => vec![row],
        })
        .collect();
    ReviewFile {
        path: display_path(&change.path, home),
        purposes: change
            .purposes
            .iter()
            .map(|purpose| match purpose {
                Purpose::Hooks => FilePurpose::Hooks,
                Purpose::GuardScript => FilePurpose::GuardScript,
            })
            .collect(),
        kind: match change.kind {
            ChangeKind::Create => FileChangeKind::Create,
            ChangeKind::Modify => FileChangeKind::Modify,
            ChangeKind::Delete => FileChangeKind::Delete,
        },
        backup: change.backup.as_deref().map(|b| display_path(b, home)),
        added: count(diff.added),
        removed: count(diff.removed),
        rows,
    }
}

fn review(id: &str, action: ReviewAction, plan: &Plan, home: &Path, installed: bool) -> Review {
    let (added, removed) = plan.totals();
    Review {
        id: id.to_owned(),
        action,
        integration: "Claude Code".to_owned(),
        installed,
        files: plan
            .changes
            .iter()
            .map(|change| review_file(change, home))
            .collect(),
        added: count(added),
        removed: count(removed),
        empty: plan.is_empty(),
        dev_warning: None,
        probe_hooks: None,
        planned_for: None,
        findings: plan
            .findings
            .iter()
            .filter_map(|finding| match finding {
                Finding::RemovedByUser { entry, .. } => Some(ReviewFinding::RemovedByUser {
                    entry: entry.clone(),
                }),
                Finding::InUserGroup { entry, .. } => Some(ReviewFinding::InUserGroup {
                    entry: entry.clone(),
                }),
                // Repair's findings; a Connect points the guard at this build.
                _ => None,
            })
            .collect(),
    }
}

/// The installer in Tauri's state: `None` when the home directory is unknown.
pub struct InstallerState(pub Option<Arc<Installer>>);

impl InstallerState {
    fn get(&self) -> Result<Arc<Installer>, InstallerError> {
        self.0.clone().ok_or_else(InstallerError::unavailable)
    }
}

/// Sent after Connect or Disconnect changed the integration's state.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
pub struct ConnectionChanged {
    pub status: ConnectionStatus,
}

/// Sent when the user picks Connect or Disconnect in the app menu: the webview opens the review.
#[derive(Debug, Clone, Serialize, Type, tauri_specta::Event)]
pub struct ConnectionMenuPicked {
    pub action: ReviewAction,
}

/// Runs `work` on the blocking pool: the installer reads and writes files.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, InstallerError> + Send + 'static,
) -> Result<T, InstallerError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| InstallerError::new(InstallerErrorKind::Other, e.to_string()))?
}

/// Whether Claude Code is connected to Nakama. Reads the files; writes nothing.
#[tauri::command]
#[specta::specta]
pub async fn installer_status(
    state: State<'_, InstallerState>,
) -> Result<ConnectionStatus, InstallerError> {
    let installer = state.get()?;
    blocking(move || Ok(installer.settled_status())).await
}

/// Plans Connect or Disconnect for Claude Code and returns the preview. Writes nothing; the plan
/// stays in the backend until [`installer_confirm`] or [`installer_cancel`].
#[tauri::command]
#[specta::specta]
pub async fn installer_preview(
    state: State<'_, InstallerState>,
    action: ReviewAction,
) -> Result<Review, InstallerError> {
    let installer = state.get()?;
    blocking(move || installer.preview(action)).await
}

/// Applies the preview `id` if no file changed since it was made; otherwise writes nothing and
/// returns the new preview to show.
#[tauri::command]
#[specta::specta]
pub async fn installer_confirm<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, InstallerState>,
    id: String,
) -> Result<ConfirmOutcome, InstallerError> {
    let installer = state.get()?;
    let (result, status) = blocking(move || {
        let result = installer.confirm(&id);
        let status = installer.status_after(&result);
        Ok((result, status))
    })
    .await?;
    if let Some(status) = status {
        announce(&app, status);
    }
    result
}

/// Updates the app menu and tells the webview, after an apply that may have changed the state.
pub fn announce<R: Runtime>(app: &AppHandle<R>, status: ConnectionStatus) {
    menu::update(app, status.state);
    crate::tray::reporting_changed(app, status.reporting.state == ReportingState::NotReporting);
    if let Err(error) = (ConnectionChanged { status }).emit(app) {
        tracing::warn!(%error, "could not send connection_changed to the webview");
    }
}

/// Drops the preview `id`. Runs off the main thread: it waits for a confirm in progress, which
/// holds the preview while it writes.
#[tauri::command]
#[specta::specta]
pub async fn installer_cancel(
    state: State<'_, InstallerState>,
    id: String,
) -> Result<(), InstallerError> {
    let installer = state.get()?;
    blocking(move || {
        installer.cancel(&id);
        Ok(())
    })
    .await
}
