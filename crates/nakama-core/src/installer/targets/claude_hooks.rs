//! Claude Code's hooks target: one hook group per event of PRD 04's table in
//! `~/.claude/settings.json`, each running the guard script.
//!
//! An entry, in exec form (Claude Code 2.1.139 and later; spec question Q35), appended to the
//! event's array:
//!
//! ```json
//! { "hooks": [{ "type": "command", "command": "/Users/me/.nakama/bin/nakama-hook", "args": ["Stop"] }] }
//! ```
//!
//! and as a shell command line on older versions, and when the version is unknown:
//!
//! ```json
//! { "hooks": [{ "type": "command", "command": "'/Users/me/.nakama/bin/nakama-hook' SessionStart", "async": true }] }
//! ```
//!
//! `Stop`, `StopFailure` and `SessionEnd` run sync, so Claude Code does not cancel them as the
//! session exits (Q34), and `PermissionRequest` runs sync because Claude Code reads its answer;
//! every other hook is `async`, off the critical path (PRD 05 FR-11a).
//!
//! `PermissionRequest`'s entry also sets a `timeout` of one day
//! ([`nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`]): the helper holds the request until
//! the user answers (RPL-1, spec question Q82), and Claude Code's default of 600 s would end a
//! hold nobody answered after ten minutes. The session shows its own prompt for the whole hold, so
//! the long timeout never blocks it:
//!
//! ```json
//! { "hooks": [{ "type": "command", "command": "/Users/me/.nakama/bin/nakama-hook", "args": ["PermissionRequest"], "timeout": 86400 }] }
//! ```
//!
//! # The version-aware plan (INS-8)
//!
//! The plan holds for the oldest Claude Code that reads the file: the terminal's and Claude
//! Desktop's bundled one (Q45, [`ClaudeCodeVersions`]). For a known version it installs each event
//! of [`EVENTS`] and [`ADDITIONAL_EVENTS`] that version has ([`FIRST_VERSIONS`]), in exec form from
//! [`EXEC_FORM_SINCE`]. A Connect installs exactly that set. When the version changes, the repair
//! (the launch check) follows spec question Q51's answer:
//!
//! - **On its own**, for safety: it retires the hooks an older reader lacks, and turns exec form
//!   into a shell command line for a reader without `args`. The retired hooks are recorded
//!   (`TargetMarker::retired`), reported ([`Finding::Retired`]), and what the marker recorded under
//!   them is forgotten, so Disconnect still restores the file byte for byte.
//! - **Through a reviewed Connect**: a hook every reader now has ([`Finding::Available`]) and exec
//!   form now available ([`Finding::NewForm`]) make the integration need attention. A repair adds
//!   nothing.
//!
//! A version older than [`OLDEST_SUPPORTED`] counts as unknown. With the version unknown, nothing
//! installed changes (PRD 05 FR-11a): the recorded hooks stay, each handler in its own form, and a
//! fresh Connect installs the conservative set ([`planned_events`] of `None`) as a shell command
//! line.
//!
//! [`ClaudeCodeVersions`]: crate::installer::ClaudeCodeVersions
//!
//! Nakama's handlers are found per handler, by the guard's path suffix (INS-P1): a group whose
//! every handler is Nakama's is Nakama's group; a Nakama handler the user moved into a group of
//! their own is left there by Connect and taken out alone by Disconnect.
//!
//! Connect and repair keep Nakama's entries current field by field: only `type`, `command`,
//! `args` and `async` are Nakama's, and `timeout` on `PermissionRequest` ([`owned_fields`]), so a
//! `matcher`, or a `timeout` on any other hook, the user added stays. With an
//! unknown version, an installed entry keeps its form (PRD 05 FR-11a); the form Connect used is
//! recorded in the marker for entries added later.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::installer::error::InstallError;
use crate::installer::guard::sh_quote;
use crate::installer::json_edit::{
    Container, Dialect, Document, EditError, EditMarker, JsonPath, Segment,
};
use crate::installer::marker::{FileMarker, TargetMarker};
use crate::installer::paths::{GUARD_TAIL, Paths};
use crate::installer::target::{
    Action, Detection, FileChange, Finding, Purpose, Target, TargetId, TargetPlan, Workspace,
};

/// The hook events Nakama installs on every version it knows: every hook in PRD 04's mapping
/// table, each from its first version ([`FIRST_VERSIONS`]). With the version unknown, a fresh
/// Connect installs these.
pub const EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "StopFailure",
    "SessionEnd",
];

/// The additional hooks (PRD 04, HKH-P1b) the plan installs only where every Claude Code that
/// reads `settings.json` has them (INS-8): `Elicitation` and `ElicitationResult` (HKH-3), and
/// `SubagentStart` and `SubagentStop` (HKH-6). All four are `async`: the helper never returns a
/// decision for them, and none fires as a session ends. `PostToolBatch` is left out (nothing maps
/// it, and it repeats every call's full output), and so are `PreCompact` and `PostCompact` until
/// HKH-6 shows a compacting state.
pub const ADDITIONAL_EVENTS: &[&str] = &[
    "Elicitation",
    "ElicitationResult",
    "SubagentStart",
    "SubagentStop",
];

/// Hook events a development build also installs for a probe capture (HKH-P1b), when the app is
/// started with `NAKAMA_PROBE_EXTRA_HOOKS=1`: the hooks the plan leaves out. The helper maps none
/// of them: it only lets the debug capture record them. None is in the shared async rule, so they
/// are installed sync, the safe default (`PreCompact` can return a decision, and a sync hook is
/// not cancelled as the session ends). They do not depend on the version. A Connect without the
/// switch removes them; Repair leaves them as they are either way. Release builds have no such
/// list.
#[cfg(debug_assertions)]
pub const PROBE_EXTRA_EVENTS: &[&str] = &["PostToolBatch", "PreCompact", "PostCompact"];

/// How sure a hook's first version is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Evidence {
    /// Claude Code's changelog says the version added it.
    Added,
    /// No changelog entry adds it; this is the first version whose entry names it. It may be
    /// older, so this version is the conservative choice: later than the truth, never earlier.
    FirstMentioned,
}

/// The first Claude Code version with a hook event or field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstVersion {
    pub name: &'static str,
    pub version: ClaudeCodeVersion,
    pub evidence: Evidence,
}

const fn first(
    name: &'static str,
    (major, minor, patch): (u32, u32, u32),
    evidence: Evidence,
) -> FirstVersion {
    FirstVersion {
        name,
        version: ClaudeCodeVersion::new(major, minor, patch),
        evidence,
    }
}

/// The first version of every event Nakama installs, from Claude Code's changelog
/// (<https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md>, checked line by line on
/// 2026-12-01). Hooks shipped in 1.0.38 with `PreToolUse`, `PostToolUse`, `Notification` and
/// `Stop`. No entry adds `PostToolUseFailure`; 2.1.119 is the first to name it.
///
/// Before 2.1.101, an event name Claude Code does not know made it ignore the whole
/// `settings.json`, every other setting and hook included; since then it skips the event with a
/// warning. So a hook is never installed for a version older than its first.
pub const FIRST_VERSIONS: &[FirstVersion] = &[
    first("PreToolUse", (1, 0, 38), Evidence::Added),
    first("PostToolUse", (1, 0, 38), Evidence::Added),
    first("Notification", (1, 0, 38), Evidence::Added),
    first("Stop", (1, 0, 38), Evidence::Added),
    first("SubagentStop", (1, 0, 41), Evidence::Added),
    first("UserPromptSubmit", (1, 0, 54), Evidence::Added),
    first("SessionStart", (1, 0, 62), Evidence::Added),
    first("SessionEnd", (1, 0, 85), Evidence::Added),
    first("SubagentStart", (2, 0, 43), Evidence::Added),
    first("PermissionRequest", (2, 0, 45), Evidence::Added),
    first("Elicitation", (2, 1, 76), Evidence::Added),
    first("ElicitationResult", (2, 1, 76), Evidence::Added),
    first("StopFailure", (2, 1, 78), Evidence::Added),
    first("PostToolUseFailure", (2, 1, 119), Evidence::FirstMentioned),
];

/// The first version of `event`; `None` for an event not in [`FIRST_VERSIONS`].
#[must_use]
pub fn first_version(event: &str) -> Option<ClaudeCodeVersion> {
    FIRST_VERSIONS
        .iter()
        .find(|first| first.name == event)
        .map(|first| first.version)
}

/// The oldest Claude Code Nakama plans for: 2.1.101, the first that skips an event name it does
/// not know instead of ignoring the whole `settings.json`. With an older reader, one hook it lacks
/// would void every setting in the file, so Nakama does not plan for it: the version counts as
/// unknown, nothing installed changes, and the status names the Claude Code to update
/// ([`ClaudeCodeVersions::unsupported`]). Every version from this one has the `async` field (the
/// first changelog entry to name async hooks is 2.1.23), so every hook that may be is `async`.
///
/// [`ClaudeCodeVersions::unsupported`]: crate::installer::ClaudeCodeVersions::unsupported
pub const OLDEST_SUPPORTED: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 101);

/// The hook events to install for `version`, in install order: every event of [`EVENTS`] and
/// [`ADDITIONAL_EVENTS`] that version has. With the version unknown (or older than
/// [`OLDEST_SUPPORTED`]), those of [`OLDEST_SUPPORTED`], the oldest reader Nakama plans for: the
/// conservative set.
#[must_use]
pub fn planned_events(version: Option<ClaudeCodeVersion>) -> Vec<&'static str> {
    let version = version
        .filter(|&version| version >= OLDEST_SUPPORTED)
        .unwrap_or(OLDEST_SUPPORTED);
    EVENTS
        .iter()
        .chain(ADDITIONAL_EVENTS)
        .copied()
        .filter(|&event| first_version(event).is_some_and(|first| first <= version))
        .collect()
}

/// Whether `event` is one the plan installs on some version: in [`EVENTS`] or
/// [`ADDITIONAL_EVENTS`].
fn is_planned_event(event: &str) -> bool {
    EVENTS.contains(&event) || ADDITIONAL_EVENTS.contains(&event)
}

/// What a new `settings.json` starts from. Disconnect removes a file Nakama created once it is
/// back to exactly this.
const NEW_FILE: &str = "{}\n";

/// The mode of a `settings.json` Nakama creates. An existing file keeps its own.
const NEW_FILE_MODE: u32 = 0o644;

/// A Claude Code version, as `claude --version` prints it (`2.1.322 (Claude Code)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ClaudeCodeVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ClaudeCodeVersion {
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Reads the version from `claude --version` output; `None` if there is none.
    #[must_use]
    pub fn parse(output: &str) -> Option<Self> {
        let word = output.split_whitespace().next()?;
        let mut parts = word.split('.').map(str::parse::<u32>);
        let version = Self::new(
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        );
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for ClaudeCodeVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The first Claude Code version with a hook's `args` (exec form): its changelog for 2.1.139 adds
/// "hook `args: string[]` field (exec form) that spawns the command directly without a shell".
pub const EXEC_FORM_SINCE: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 139);

/// How a hook entry runs the guard (Q35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookForm {
    /// `command` is the guard and `args` the event: Claude Code starts it without a shell.
    Exec,
    /// `command` is a shell command line, run through the user's `$SHELL`.
    Shell,
}

/// The hook form for a Claude Code version: exec form from [`EXEC_FORM_SINCE`], a shell command
/// line before it, and a shell command line when the version is unknown, since that works on every
/// version.
///
/// With an unknown version the target also leaves entries already installed in their form (PRD 05
/// FR-11a), and adds new ones in the form the marker recorded, if any.
#[must_use]
pub fn hook_form(version: Option<ClaudeCodeVersion>) -> HookForm {
    match version {
        Some(version) if version >= EXEC_FORM_SINCE => HookForm::Exec,
        _ => HookForm::Shell,
    }
}

/// The fields of a hook handler that are Nakama's on every event. Anything else the user adds to
/// Nakama's handler or group (a `matcher`, a `timeout` on most events) is theirs and stays.
const OWNED_FIELDS: [&str; 4] = ["type", "command", "args", "async"];

/// [`OWNED_FIELDS`] and `timeout`: the fields of Nakama's handler on an event whose `timeout`
/// Nakama sets ([`nakama_schema::hooks::timeout_secs`], `PermissionRequest`).
const OWNED_FIELDS_WITH_TIMEOUT: [&str; 5] = ["type", "command", "args", "async", "timeout"];

/// The fields of Nakama's handler on `event` that are Nakama's.
fn owned_fields(event: &str) -> &'static [&'static str] {
    if nakama_schema::hooks::timeout_secs(event).is_some() {
        &OWNED_FIELDS_WITH_TIMEOUT
    } else {
        &OWNED_FIELDS
    }
}

/// The form an installed handler is in.
fn form_of(handler: &Value) -> HookForm {
    if handler.get("args").is_some() {
        HookForm::Exec
    } else {
        HookForm::Shell
    }
}

/// Whether `event`'s entry is `async` (Q34): not for decision hooks, and not for the hooks that
/// fire as a session ends. The rule lives in `nakama-schema`, so the helper picks its time budgets
/// (Q33) from the same answer.
pub use nakama_schema::hooks::runs_async;

#[derive(Debug, Serialize)]
struct Handler {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    args: Option<Vec<String>>,
    #[serde(rename = "async", skip_serializing_if = "std::ops::Not::not")]
    run_async: bool,
    /// Seconds Claude Code lets the hook run, when Nakama sets it (`PermissionRequest`).
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<u32>,
}

/// Nakama's hook group for one event.
#[derive(Debug, Serialize)]
pub struct Group {
    hooks: Vec<Handler>,
}

/// Nakama's group for `event`, running the guard at `guard` in `form`.
#[must_use]
pub fn group(guard: &Path, event: &str, form: HookForm) -> Group {
    Group {
        hooks: vec![handler(guard, event, form)],
    }
}

fn handler(guard: &Path, event: &str, form: HookForm) -> Handler {
    let guard = guard.to_string_lossy();
    let (command, args) = match form {
        HookForm::Exec => (guard.into_owned(), Some(vec![event.to_owned()])),
        HookForm::Shell => (format!("{} {event}", sh_quote(&guard)), None),
    };
    Handler {
        kind: "command",
        command,
        args,
        run_async: runs_async(event),
        timeout: nakama_schema::hooks::timeout_secs(event),
    }
}

/// A shell command line's first word, unquoted, and the rest.
fn first_word(cmd: &str) -> (String, &str) {
    let mut word = String::new();
    let mut in_single = false;
    let mut chars = cmd.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' => in_single = !in_single,
            '\\' if !in_single => {
                if let Some((_, next)) = chars.next() {
                    word.push(next);
                }
            }
            ' ' | '\t' if !in_single => return (word, cmd[i..].trim_start()),
            _ => word.push(c),
        }
    }
    (word, "")
}

/// Whether a hook handler is Nakama's: its program (exec form: `command`; shell form: the command
/// line's first word) ends in the guard's path suffix.
#[must_use]
pub fn is_nakama_handler(handler: &Value) -> bool {
    let Some(cmd) = handler.get("command").and_then(Value::as_str) else {
        return false;
    };
    if handler.get("args").is_some() {
        cmd.ends_with(GUARD_TAIL)
    } else {
        first_word(cmd).0.ends_with(GUARD_TAIL)
    }
}

/// Whether a hook group is Nakama's: it has handlers, and all of them are Nakama's.
#[must_use]
pub fn is_nakama_group(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hs| !hs.is_empty() && hs.iter().all(is_nakama_handler))
}

fn has_nakama_handler(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hs| hs.iter().any(is_nakama_handler))
}

/// Makes the fields of the handler at `path` (now `current`) that are Nakama's on `event`
/// ([`owned_fields`]) equal `want`'s, field by field, so the user's own fields on Nakama's handler
/// stay as they are.
fn update_owned_fields(
    doc: &mut Document,
    path: &JsonPath,
    event: &str,
    current: &Value,
    want: &Value,
    edits: &mut EditMarker,
) -> Result<(), EditError> {
    for &key in owned_fields(event) {
        match (current.get(key), want.get(key)) {
            (a, b) if a == b => {}
            (Some(_), Some(value)) => doc.replace(&path.key(key), value)?,
            (None, Some(value)) => {
                doc.insert_member(path, key, value, edits)?;
            }
            (Some(_), None) => {
                doc.remove(&path.key(key), edits)?;
            }
            (None, None) => unreachable!("equal"),
        }
    }
    Ok(())
}

/// `settings` without the fields that are Nakama's ([`owned_fields`]) of every Nakama handler, on
/// any event. Positions stay, so a handler that moved, or a user's handler that changed, still
/// shows.
#[must_use]
pub fn without_owned_fields(mut settings: Value) -> Value {
    let groups = settings
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|events| events.iter_mut())
        .filter_map(|(event, groups)| Some((owned_fields(event), groups.as_array_mut()?)))
        .flat_map(|(owned, groups)| groups.iter_mut().map(move |group| (owned, group)));
    for (owned, group) in groups {
        let handlers = group
            .get_mut("hooks")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten();
        for handler in handlers {
            if is_nakama_handler(handler)
                && let Some(fields) = handler.as_object_mut()
            {
                for &key in owned {
                    fields.remove(key);
                }
            }
        }
    }
    settings
}

/// The events on which `settings` has a Nakama handler.
fn nakama_events(settings: &Value) -> BTreeSet<String> {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, groups)| {
            groups
                .as_array()
                .is_some_and(|groups| groups.iter().any(has_nakama_handler))
        })
        .map(|(event, _)| event.clone())
        .collect()
}

/// `settings` with Nakama's groups and handlers on `events` taken out, then those events' arrays
/// if that left them empty, then `hooks` if that left it empty: what a retirement of `events`
/// leaves (Nakama prunes the keys it created once they are empty).
fn without_nakama_on(mut settings: Value, events: &BTreeSet<String>) -> Value {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return settings;
    };
    for event in events {
        let Some(groups) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
            continue;
        };
        groups.retain(|group| !is_nakama_group(group));
        for group in groups.iter_mut() {
            if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                handlers.retain(|handler| !is_nakama_handler(handler));
            }
        }
        if groups.is_empty() {
            hooks.remove(event);
        }
    }
    if hooks.is_empty()
        && !events.is_empty()
        && let Some(fields) = settings.as_object_mut()
    {
        fields.remove("hooks");
    }
    settings
}

/// What a repair from `before` to `after` must leave unchanged: everything but the
/// fields of Nakama's handlers that are Nakama's ([`owned_fields`]), and, on the events the repair's plan retired
/// (`retired`), Nakama's handlers and the empty keys they leave. A repair adds no group (INS-8),
/// so nothing else may differ. The retired events come from the plan, not from comparing
/// `before` and `after`: a change that takes Nakama's group off any other event differs.
#[must_use]
pub fn users_part(before: Value, after: Value, retired: &BTreeSet<String>) -> (Value, Value) {
    let users = |settings| without_owned_fields(without_nakama_on(settings, retired));
    (users(before), users(after))
}

/// Claude Code's hooks in its user `settings.json`.
#[derive(Debug, Clone)]
pub struct ClaudeHooksTarget {
    config_dir: PathBuf,
    settings: PathBuf,
    guard: PathBuf,
    /// The oldest supported reader's version; `None` when unknown or too old.
    version: Option<ClaudeCodeVersion>,
    /// The version the hooks' form follows, when older than [`version`](Self::version): the
    /// oldest install found, which may be the one in use (Q59).
    form_version: Option<ClaudeCodeVersion>,
    /// Also install [`PROBE_EXTRA_EVENTS`] (development builds only).
    #[cfg(debug_assertions)]
    probe_extra_hooks: bool,
}

/// What a plan does to one installed handler's form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormChange {
    None,
    /// Exec form on a reader without `args`: rewritten as a shell command line on its own, since
    /// that reader would start the guard with no event (a repair, for safety).
    ToShell,
    /// A shell command line where every reader has exec form: left for a reviewed Connect.
    ExecAvailable,
}

impl ClaudeHooksTarget {
    pub const ID: TargetId = TargetId("claude-code-hooks");

    /// The target for `paths` and the oldest Claude Code `version` that reads its settings
    /// ([`ClaudeCodeVersions::planned`]), `None` when it cannot be read. A version older than
    /// [`OLDEST_SUPPORTED`] counts as unknown. The hooks and their form follow it
    /// ([`planned_events`], [`hook_form`]).
    ///
    /// [`ClaudeCodeVersions::planned`]: crate::installer::ClaudeCodeVersions::planned
    #[must_use]
    pub fn new(paths: &Paths, version: Option<ClaudeCodeVersion>) -> Self {
        Self {
            config_dir: paths.claude_config_dir.clone(),
            settings: paths.claude_settings(),
            guard: paths.guard(),
            version: version.filter(|&version| version >= OLDEST_SUPPORTED),
            form_version: None,
            #[cfg(debug_assertions)]
            probe_extra_hooks: false,
        }
    }

    /// This target, with the hooks' form following `form_version` when it is older than the
    /// planned version ([`ClaudeCodeVersions::planned_form`], Q59): a shell command line unless
    /// every install found has exec form. The events still follow the planned version.
    ///
    /// [`ClaudeCodeVersions::planned_form`]: crate::installer::ClaudeCodeVersions::planned_form
    #[must_use]
    pub const fn with_form_version(mut self, form_version: Option<ClaudeCodeVersion>) -> Self {
        self.form_version = form_version;
        self
    }

    /// This target, also installing [`PROBE_EXTRA_EVENTS`] when `on` (HKH-P1b). Development
    /// builds only.
    #[cfg(debug_assertions)]
    #[must_use]
    pub const fn with_probe_extra_hooks(mut self, on: bool) -> Self {
        self.probe_extra_hooks = on;
        self
    }

    /// The probe switch's extra events (development builds only); empty without it.
    #[cfg_attr(not(debug_assertions), allow(clippy::unused_self))]
    fn probe_events(&self) -> &'static [&'static str] {
        #[cfg(debug_assertions)]
        if self.probe_extra_hooks {
            return PROBE_EXTRA_EVENTS;
        }
        &[]
    }

    /// The events Connect installs and Repair keeps. For a known version, [`planned_events`].
    /// With it unknown, nothing installed changes (PRD 05 FR-11a): the recorded entries the plan
    /// knows, or, when nothing is recorded, the conservative set ([`planned_events`] of `None`).
    /// Then the probe's extra events, with the switch.
    fn events(&self, entries: &BTreeSet<String>) -> Vec<&'static str> {
        let mut events = match self.version {
            Some(_) => planned_events(self.version),
            None if entries.iter().any(|e| is_planned_event(e)) => EVENTS
                .iter()
                .chain(ADDITIONAL_EVENTS)
                .copied()
                .filter(|&event| entries.contains(event))
                .collect(),
            None => planned_events(None),
        };
        for &event in self.probe_events() {
            if !events.contains(&event) {
                events.push(event);
            }
        }
        events
    }

    /// The form the version calls for, or the older form version's ([`with_form_version`]);
    /// `None` when the version is unknown.
    ///
    /// [`with_form_version`]: Self::with_form_version
    fn known_form(&self) -> Option<HookForm> {
        self.version.map(|version| {
            let form = self.form_version.map_or(version, |form| form.min(version));
            hook_form(Some(form))
        })
    }

    /// The form for an installed handler now in `current`, and what that changes. A Connect
    /// moves it to the version's form; a repair only moves exec form to a shell command line on a
    /// reader without `args`. With the version unknown it keeps its form (FR-11a).
    fn form_for(&self, current: HookForm, restore: bool) -> (HookForm, FormChange) {
        match (self.known_form(), current) {
            (Some(want), _) if restore => (want, FormChange::None),
            (Some(HookForm::Shell), HookForm::Exec) => (HookForm::Shell, FormChange::ToShell),
            (Some(HookForm::Exec), HookForm::Shell) => (current, FormChange::ExecAvailable),
            _ => (current, FormChange::None),
        }
    }

    fn parse(&self, text: &str) -> Result<Document, InstallError> {
        Document::parse(text, Dialect::Json).map_err(|e| InstallError::parse(&self.settings, e))
    }

    /// Adds or updates Nakama's group for every event of `events`. New groups are written in
    /// `new_form`. `restore` (Connect) also adds the groups the user removed; a repair reports
    /// those, and adds nothing at all: a planned event never installed is reported as
    /// [`Finding::Available`], for a Connect the user reviews (INS-8). Returns the form changes it
    /// made or left.
    #[expect(
        clippy::too_many_arguments,
        reason = "one planning step; a struct would only rename them"
    )]
    fn connect(
        &self,
        doc: &mut Document,
        edits: &mut EditMarker,
        entries: &BTreeSet<String>,
        events: &[&'static str],
        restore: bool,
        new_form: HookForm,
        findings: &mut Vec<Finding>,
    ) -> Result<FormChanges, InstallError> {
        let edit = || InstallError::edit(&self.settings);
        let hooks = JsonPath::keys(["hooks"]);
        let connected = !entries.is_empty();
        let mut changes = FormChanges::default();
        for &event in events {
            let array = hooks.key(event);
            let groups = match doc.value(&array).map_err(edit())? {
                Some(Value::Array(groups)) => groups,
                _ => Vec::new(),
            };
            let installed = entries.contains(event);
            if let Some(i) = groups.iter().position(is_nakama_group) {
                let handlers = groups[i]["hooks"].as_array().cloned().unwrap_or_default();
                for (j, current) in handlers.iter().enumerate() {
                    let (form, change) = self.form_for(form_of(current), restore);
                    changes.to_shell |= change == FormChange::ToShell;
                    changes.exec_available |= change == FormChange::ExecAvailable;
                    let want = serde_json::to_value(handler(&self.guard, event, form))
                        .expect("a hook handler serializes");
                    let path = array.index(i).key("hooks").index(j);
                    update_owned_fields(doc, &path, event, current, &want, edits).map_err(edit())?;
                }
            } else if groups.iter().any(has_nakama_handler) {
                findings.push(Finding::InUserGroup {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            } else if restore {
                let group = group(&self.guard, event, new_form);
                let root = JsonPath::root();
                doc.ensure(&root, "hooks", Container::Object, edits)
                    .and_then(|hooks| doc.ensure(&hooks, event, Container::Array, edits))
                    .and_then(|array| doc.append(&array, &group, edits))
                    .map_err(edit())?;
            } else if installed {
                findings.push(Finding::RemovedByUser {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            } else if connected && is_planned_event(event) {
                findings.push(Finding::Available {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            }
        }
        Ok(changes)
    }

    /// Removes Nakama's groups and handlers on every event `retire` picks, then the keys Nakama
    /// created that are left empty (an unknown event key, even empty, would void the file for a
    /// reader before 2.1.101). What Nakama recorded under those events is no longer Nakama's:
    /// forgotten, so a key the user writes there later survives a Disconnect.
    fn retire(
        &self,
        doc: &mut Document,
        edits: &mut EditMarker,
        retire: impl Fn(&str) -> bool,
    ) -> Result<(), InstallError> {
        self.remove_nakama(doc, edits, &retire)?;
        doc.prune_created(edits)
            .map_err(InstallError::edit(&self.settings))?;
        let hooks = JsonPath::keys(["hooks"]);
        let stale: Vec<JsonPath> = edits
            .paths()
            .filter_map(|path| match path.segments() {
                [Segment::Key(root), Segment::Key(event), ..]
                    if root == "hooks" && retire(event) =>
                {
                    Some(hooks.key(event))
                }
                _ => None,
            })
            .collect();
        for path in stale {
            edits.forget_under(&path);
        }
        Ok(())
    }

    /// Removes every Nakama group and handler, on any event, then the keys Nakama created.
    fn disconnect(&self, doc: &mut Document, edits: &EditMarker) -> Result<(), InstallError> {
        self.remove_nakama(doc, edits, &|_| true)?;
        doc.prune_created(edits)
            .map_err(InstallError::edit(&self.settings))
    }

    /// Removes every Nakama group and handler on each event `remove` picks.
    fn remove_nakama(
        &self,
        doc: &mut Document,
        edits: &EditMarker,
        remove: &dyn Fn(&str) -> bool,
    ) -> Result<(), InstallError> {
        let edit = || InstallError::edit(&self.settings);
        let hooks = JsonPath::keys(["hooks"]);
        if let Some(Value::Object(events)) = doc.value(&hooks).map_err(edit())? {
            for event in events.keys().filter(|event| remove(event)) {
                let array = hooks.key(event);
                doc.remove_elements_where(&array, is_nakama_group, edits)
                    .map_err(edit())?;
                if let Some(Value::Array(groups)) = doc.value(&array).map_err(edit())? {
                    for index in 0..groups.len() {
                        let handlers = array.index(index).key("hooks");
                        doc.remove_elements_where(&handlers, is_nakama_handler, edits)
                            .map_err(edit())?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A repair of the settings in `text` (Q51): Nakama's fields brought up to date, exec form
    /// turned into a shell command line for a reader without `args`, and the hooks an older reader
    /// lacks retired, on their own; additions and exec form left for a reviewed Connect, and
    /// reported. Returns the new text, and whether a handler went to shell form.
    #[expect(
        clippy::too_many_arguments,
        reason = "one planning step; a struct would only rename them"
    )]
    fn repair(
        &self,
        text: &str,
        edits: &mut EditMarker,
        entries: &mut BTreeSet<String>,
        retired: &mut BTreeSet<String>,
        events: &[&'static str],
        form: HookForm,
        findings: &mut Vec<Finding>,
    ) -> Result<(String, bool), InstallError> {
        let mut doc = self.parse(text)?;
        let changes = self.connect(&mut doc, edits, entries, events, false, form, findings)?;
        if changes.exec_available {
            findings.push(Finding::NewForm { target: Self::ID });
        }
        // With the version unknown, nothing installed changes (FR-11a). The probe's extra hooks
        // stay either way.
        let newly = self.to_retire(&doc, entries, events)?;
        if !newly.is_empty() {
            self.retire(&mut doc, edits, |event| newly.contains(event))?;
            entries.retain(|e| !newly.contains(e));
            retired.extend(newly);
        }
        findings.extend(
            retired
                .iter()
                .filter(|e| !events.contains(&e.as_str()))
                .map(|entry| Finding::Retired {
                    target: Self::ID,
                    entry: entry.clone(),
                }),
        );
        Ok((doc.into_string(), changes.to_shell))
    }

    /// The installed entries a repair retires: those the known version lacks that still have a
    /// Nakama handler in `doc`. One the user removed stays recorded as removed, so a later
    /// upgrade does not count it as available.
    fn to_retire(
        &self,
        doc: &Document,
        entries: &BTreeSet<String>,
        events: &[&'static str],
    ) -> Result<BTreeSet<String>, InstallError> {
        if self.version.is_none() {
            return Ok(BTreeSet::new());
        }
        let mut retired = BTreeSet::new();
        for event in entries
            .iter()
            .filter(|e| is_planned_event(e) && !events.contains(&e.as_str()))
        {
            let array = JsonPath::keys(["hooks", event.as_str()]);
            let present = match doc.value(&array) {
                Ok(Some(Value::Array(groups))) => groups.iter().any(has_nakama_handler),
                Ok(_) => false,
                Err(error) => return Err(InstallError::edit(&self.settings)(error)),
            };
            if present {
                retired.insert(event.clone());
            }
        }
        Ok(retired)
    }
}

/// The form changes a plan made or left, over all handlers.
#[derive(Debug, Clone, Copy, Default)]
struct FormChanges {
    /// Some handler went from exec form to a shell command line ([`FormChange::ToShell`]).
    to_shell: bool,
    /// Some handler is a shell command line every reader could run in exec form
    /// ([`FormChange::ExecAvailable`]).
    exec_available: bool,
}

/// Whether the settings in `text` hold a Nakama handler on any event.
fn has_any_nakama(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|settings| !nakama_events(&settings).is_empty())
}

impl Target for ClaudeHooksTarget {
    fn id(&self) -> TargetId {
        Self::ID
    }

    fn detect(&self) -> Detection {
        Detection {
            installed: self.config_dir.is_dir(),
        }
    }

    fn plan(
        &self,
        action: Action,
        marker: &TargetMarker,
        files: &mut Workspace,
    ) -> Result<TargetPlan, InstallError> {
        let before = files.text(&self.settings)?.map(str::to_owned);
        let mode = files.mode(&self.settings)?.unwrap_or(NEW_FILE_MODE);
        let mut file = marker.file(&self.settings);
        let mut entries: BTreeSet<String> = marker.entries.clone();
        let mut retired: BTreeSet<String> = marker.retired.clone();
        let connected = !entries.is_empty() || !retired.is_empty();
        let events = self.events(&entries);
        // The form for groups added now: the version's, else the one recorded at the last
        // Connect, else the one that works everywhere.
        let form = self
            .known_form()
            .or(marker.hook_form)
            .unwrap_or_else(|| hook_form(None));
        let mut hook_form_now = marker.hook_form;
        let mut findings = Vec::new();
        let after = match (action, before.as_deref()) {
            (Action::Disconnect | Action::Repair, None) => {
                if action == Action::Repair {
                    findings.extend(entries.iter().map(|entry| Finding::RemovedByUser {
                        target: Self::ID,
                        entry: entry.clone(),
                    }));
                    if connected {
                        findings.push(Finding::NoHooks { target: Self::ID });
                    }
                } else {
                    entries.clear();
                    retired.clear();
                    file = FileMarker::default();
                }
                None
            }
            (Action::Disconnect, Some(text)) => {
                let mut doc = self.parse(text)?;
                self.disconnect(&mut doc, &file.edits)?;
                let text = doc.into_string();
                let created = file.created;
                entries.clear();
                retired.clear();
                file = FileMarker::default();
                (!created || text != NEW_FILE).then_some(text)
            }
            (Action::Connect, text) => {
                let mut doc = self.parse(text.unwrap_or(NEW_FILE))?;
                self.connect(
                    &mut doc,
                    &mut file.edits,
                    &entries,
                    &events,
                    true,
                    form,
                    &mut findings,
                )?;
                // A Connect installs exactly `events`: Nakama's entries on any other event go (a
                // hook the version lacks, the probe's after a Connect without the switch).
                self.retire(&mut doc, &mut file.edits, |event| !events.contains(&event))?;
                file.created |= text.is_none();
                entries = events.iter().map(|&e| e.to_owned()).collect();
                retired.clear();
                hook_form_now = Some(form);
                Some(doc.into_string())
            }
            (Action::Repair, Some(text)) => {
                let (text, to_shell) = self.repair(
                    text,
                    &mut file.edits,
                    &mut entries,
                    &mut retired,
                    &events,
                    form,
                    &mut findings,
                )?;
                if to_shell {
                    hook_form_now = Some(HookForm::Shell);
                }
                if connected && !has_any_nakama(&text) {
                    findings.push(Finding::NoHooks { target: Self::ID });
                }
                Some(text)
            }
        };
        let mut new_marker = TargetMarker {
            hook_form: if entries.is_empty() && retired.is_empty() {
                None
            } else {
                hook_form_now
            },
            entries,
            retired,
            ..TargetMarker::default()
        };
        if !file.is_empty() {
            new_marker.files.insert(self.settings.clone(), file);
        }
        files.write(&self.settings, Self::ID, Purpose::Hooks, after, mode)?;
        Ok(TargetPlan {
            marker: new_marker,
            findings,
        })
    }

    /// A repair of `settings.json` may change only what is Nakama's: the [`owned_fields`] of its
    /// handlers, and, on the events it retires for an older reader, Nakama's handlers and the
    /// empty keys they leave (INS-8). It adds no group. With those taken out ([`users_part`]), the
    /// file before and after must hold the same JSON. The events it retires are the ones the plan
    /// added to the marker's `retired`.
    ///
    /// The repair plan already edits only those, so this is a last guard against a planning bug,
    /// not a detector of outside changes: it compares the plan's own before and after. What
    /// protects the user's edits to the file is the plan itself (Nakama's entries only, entries
    /// the user removed left out), the strict JSON parse, and the check right before the rename
    /// that the file is still as the plan read it.
    fn check_repair(
        &self,
        change: &FileChange,
        old: &TargetMarker,
        new: &TargetMarker,
    ) -> Result<(), InstallError> {
        if change.path != self.settings {
            return Ok(());
        }
        let unexpected = |reason: &str| InstallError::Unexpected {
            path: self.settings.clone(),
            reason: reason.to_owned(),
        };
        let parse = |text: Option<&str>| -> Result<Value, InstallError> {
            text.map_or(Ok(Value::Null), |text| {
                serde_json::from_str(text).map_err(|_| unexpected("it is not JSON"))
            })
        };
        let retired: BTreeSet<String> = new.retired.difference(&old.retired).cloned().collect();
        let (before, after) = users_part(
            parse(change.before.as_deref())?,
            parse(change.after.as_deref())?,
            &retired,
        );
        if before == after {
            Ok(())
        } else {
            Err(unexpected(
                "the repair would change settings that are not Nakama's hooks",
            ))
        }
    }
}
