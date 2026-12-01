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
//! # The version-aware plan (INS-8)
//!
//! The plan holds for the oldest Claude Code that reads the file: the terminal's and Claude
//! Desktop's bundled one (Q45, [`ClaudeCodeVersions`]). For a known version it installs each event
//! of [`EVENTS`] and [`ADDITIONAL_EVENTS`] that version has ([`FIRST_VERSIONS`]), in exec form from
//! [`EXEC_FORM_SINCE`] and `async` from [`ASYNC_SINCE`]. A Connect installs exactly that set. A
//! repair (the launch check) follows a version change: after an upgrade it adds the hooks the new
//! version has, never one the user removed; after a downgrade it retires the hooks the old version
//! lacks, forgetting what the marker recorded under them, so Disconnect still restores the file
//! byte for byte. With the version unknown, nothing installed changes (PRD 05 FR-11a): the
//! recorded hooks stay, each handler in its own form, and a fresh Connect installs [`EVENTS`] as a
//! shell command line.
//!
//! [`ClaudeCodeVersions`]: crate::installer::ClaudeCodeVersions
//!
//! Nakama's handlers are found per handler, by the guard's path suffix (INS-P1): a group whose
//! every handler is Nakama's is Nakama's group; a Nakama handler the user moved into a group of
//! their own is left there by Connect and taken out alone by Disconnect.
//!
//! Connect and repair keep Nakama's entries current field by field: only `type`, `command`,
//! `args` and `async` are Nakama's, so a `matcher` or `timeout` the user added stays. With an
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

/// The first version known to run a hook `async`. No changelog entry adds the field: 2.1.23 is the
/// first to name async hooks ("pending async hooks"), so older versions get sync entries.
pub const ASYNC_SINCE: FirstVersion = first("async", (2, 1, 23), Evidence::FirstMentioned);

/// The hook events to install for `version`, in install order: every event of [`EVENTS`] and
/// [`ADDITIONAL_EVENTS`] that version has. With the version unknown, [`EVENTS`].
#[must_use]
pub fn planned_events(version: Option<ClaudeCodeVersion>) -> Vec<&'static str> {
    let Some(version) = version else {
        return EVENTS.to_vec();
    };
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

/// How Nakama's handlers are written for a version: the [`HookForm`], and whether `async` may be
/// used at all ([`ASYNC_SINCE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Style {
    form: HookForm,
    async_ok: bool,
}

impl Style {
    /// The style for `version`; with it unknown, the one that runs everywhere and is async where
    /// the rule says (what Connect wrote before INS-8).
    fn of_version(version: Option<ClaudeCodeVersion>) -> Self {
        Self {
            form: hook_form(version),
            async_ok: version.is_none_or(|version| version >= ASYNC_SINCE.version),
        }
    }

    /// The style for an installed handler when the version is unknown: its own form (FR-11a),
    /// and `async` where the rule says, as before INS-8. Only a version older than
    /// [`ASYNC_SINCE`] has entries without it, and a repair puts back an `async` the user changed.
    fn of_handler(handler: &Value) -> Self {
        Self {
            form: form_of(handler),
            async_ok: true,
        }
    }
}

/// The fields of a hook handler that are Nakama's. Anything else the user adds to Nakama's
/// handler or group (a `timeout`, a `matcher`) is theirs and stays.
const OWNED_FIELDS: [&str; 4] = ["type", "command", "args", "async"];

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
}

/// Nakama's hook group for one event.
#[derive(Debug, Serialize)]
pub struct Group {
    hooks: Vec<Handler>,
}

/// Nakama's group for `event`, running the guard at `guard` in `form`, on a version that runs
/// hooks `async`.
#[must_use]
pub fn group(guard: &Path, event: &str, form: HookForm) -> Group {
    styled_group(
        guard,
        event,
        Style {
            form,
            async_ok: true,
        },
    )
}

fn styled_group(guard: &Path, event: &str, style: Style) -> Group {
    Group {
        hooks: vec![handler(guard, event, style)],
    }
}

fn handler(guard: &Path, event: &str, style: Style) -> Handler {
    let guard = guard.to_string_lossy();
    let (command, args) = match style.form {
        HookForm::Exec => (guard.into_owned(), Some(vec![event.to_owned()])),
        HookForm::Shell => (format!("{} {event}", sh_quote(&guard)), None),
    };
    Handler {
        kind: "command",
        command,
        args,
        run_async: style.async_ok && runs_async(event),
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

/// Makes the [`OWNED_FIELDS`] of the handler at `path` (now `current`) equal `want`'s, field by
/// field, so the user's own fields on Nakama's handler stay as they are.
fn update_owned_fields(
    doc: &mut Document,
    path: &JsonPath,
    current: &Value,
    want: &Value,
    edits: &mut EditMarker,
) -> Result<(), EditError> {
    for key in OWNED_FIELDS {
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

/// `settings` without what is Nakama's: its groups, whole, and the [`OWNED_FIELDS`] of its
/// handlers in the user's groups, on any event; then the event arrays left empty, and `hooks` if
/// nothing is left in it. What is left is the user's, which a repair must leave exactly as it is:
/// a repair may add a group for a hook a newer version has, or retire one an older version lacks
/// (INS-8), and update Nakama's fields, but nothing else. The user's groups keep their order, so a
/// handler that moved, or a user's handler that changed, still shows.
#[must_use]
pub fn without_nakama(mut settings: Value) -> Value {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return settings;
    };
    for groups in events.values_mut().filter_map(Value::as_array_mut) {
        groups.retain(|group| !is_nakama_group(group));
        let handlers = groups
            .iter_mut()
            .filter_map(|group| group.get_mut("hooks").and_then(Value::as_array_mut))
            .flatten();
        for handler in handlers {
            if is_nakama_handler(handler)
                && let Some(fields) = handler.as_object_mut()
            {
                for key in OWNED_FIELDS {
                    fields.remove(key);
                }
            }
        }
    }
    events.retain(|_, groups| groups.as_array().is_none_or(|groups| !groups.is_empty()));
    if events.is_empty()
        && let Some(fields) = settings.as_object_mut()
    {
        fields.remove("hooks");
    }
    settings
}

/// Claude Code's hooks in its user `settings.json`.
#[derive(Debug, Clone)]
pub struct ClaudeHooksTarget {
    config_dir: PathBuf,
    settings: PathBuf,
    guard: PathBuf,
    version: Option<ClaudeCodeVersion>,
    /// Also install [`PROBE_EXTRA_EVENTS`] (development builds only).
    #[cfg(debug_assertions)]
    probe_extra_hooks: bool,
}

impl ClaudeHooksTarget {
    pub const ID: TargetId = TargetId("claude-code-hooks");

    /// The target for `paths` and the oldest Claude Code `version` that reads its settings
    /// ([`ClaudeCodeVersions::oldest`]), `None` when it cannot be read: the hooks, their form and
    /// whether they run `async` follow it ([`planned_events`], [`hook_form`], [`ASYNC_SINCE`]).
    ///
    /// [`ClaudeCodeVersions::oldest`]: crate::installer::ClaudeCodeVersions::oldest
    #[must_use]
    pub fn new(paths: &Paths, version: Option<ClaudeCodeVersion>) -> Self {
        Self {
            config_dir: paths.claude_config_dir.clone(),
            settings: paths.claude_settings(),
            guard: paths.guard(),
            version,
            #[cfg(debug_assertions)]
            probe_extra_hooks: false,
        }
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
    /// knows, or [`EVENTS`] when nothing is recorded. Then the probe's extra events, with the
    /// switch.
    fn events(&self, entries: &BTreeSet<String>) -> Vec<&'static str> {
        let mut events = match self.version {
            Some(_) => planned_events(self.version),
            None if entries.iter().any(|e| is_planned_event(e)) => EVENTS
                .iter()
                .chain(ADDITIONAL_EVENTS)
                .copied()
                .filter(|&event| entries.contains(event))
                .collect(),
            None => EVENTS.to_vec(),
        };
        for &event in self.probe_events() {
            if !events.contains(&event) {
                events.push(event);
            }
        }
        events
    }

    /// The style the version calls for; `None` when the version is unknown.
    fn known_style(&self) -> Option<Style> {
        self.version.map(|version| Style::of_version(Some(version)))
    }

    fn parse(&self, text: &str) -> Result<Document, InstallError> {
        Document::parse(text, Dialect::Json).map_err(|e| InstallError::parse(&self.settings, e))
    }

    /// Adds or updates Nakama's group for every event of `events`. New groups are written in
    /// `new_style`. `restore` also adds the groups the user removed (Connect), otherwise those are
    /// reported (Repair). A Repair of a connected integration adds a group for a planned event
    /// never installed: a hook a newer Claude Code has (INS-8). Returns the events it added a
    /// group for.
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
        new_style: Style,
        findings: &mut Vec<Finding>,
    ) -> Result<Vec<&'static str>, InstallError> {
        let edit = || InstallError::edit(&self.settings);
        let hooks = JsonPath::keys(["hooks"]);
        let connected = !entries.is_empty();
        let mut added = Vec::new();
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
                    // With an unknown version an installed handler keeps its style (FR-11a).
                    let style = self
                        .known_style()
                        .unwrap_or_else(|| Style::of_handler(current));
                    let want = serde_json::to_value(handler(&self.guard, event, style))
                        .expect("a hook handler serializes");
                    let path = array.index(i).key("hooks").index(j);
                    update_owned_fields(doc, &path, current, &want, edits).map_err(edit())?;
                }
            } else if groups.iter().any(has_nakama_handler) {
                findings.push(Finding::InUserGroup {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            } else if restore || (connected && !installed && is_planned_event(event)) {
                let group = styled_group(&self.guard, event, new_style);
                let root = JsonPath::root();
                doc.ensure(&root, "hooks", Container::Object, edits)
                    .and_then(|hooks| doc.ensure(&hooks, event, Container::Array, edits))
                    .and_then(|array| doc.append(&array, &group, edits))
                    .map_err(edit())?;
                added.push(event);
            } else if installed {
                findings.push(Finding::RemovedByUser {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            }
        }
        Ok(added)
    }

    /// Removes Nakama's groups and handlers on every event `retire` picks, then the keys Nakama
    /// created that are left empty. What Nakama recorded under those events is no longer
    /// Nakama's: forgotten, so a key the user writes there later survives a Disconnect.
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
        let events = self.events(&entries);
        // The style for groups added now: the version's, else the form recorded at the last
        // Connect, else the one that works everywhere.
        let style = self.known_style().unwrap_or_else(|| Style {
            form: marker.hook_form.unwrap_or_else(|| hook_form(None)),
            async_ok: true,
        });
        let form = style.form;
        let mut findings = Vec::new();
        let after = match (action, before.as_deref()) {
            (Action::Disconnect | Action::Repair, None) => {
                if action == Action::Repair {
                    findings.extend(entries.iter().map(|entry| Finding::RemovedByUser {
                        target: Self::ID,
                        entry: entry.clone(),
                    }));
                } else {
                    entries.clear();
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
                file = FileMarker::default();
                (!created || text != NEW_FILE).then_some(text)
            }
            (Action::Connect | Action::Repair, text) => {
                let mut doc = self.parse(text.unwrap_or(NEW_FILE))?;
                let restore = action == Action::Connect;
                let added = self.connect(
                    &mut doc,
                    &mut file.edits,
                    &entries,
                    &events,
                    restore,
                    style,
                    &mut findings,
                )?;
                if restore {
                    // A Connect installs exactly `events`: Nakama's entries on any other event
                    // go (a hook the version lacks, the probe's after a Connect without the
                    // switch).
                    self.retire(&mut doc, &mut file.edits, |event| !events.contains(&event))?;
                    file.created |= text.is_none();
                    entries = events.iter().map(|&e| e.to_owned()).collect();
                } else {
                    // A repair for a known version retires the installed hooks it lacks (a
                    // downgrade); with the version unknown, nothing installed changes (FR-11a).
                    // The probe's extra hooks stay either way. A hook the user removed stays
                    // recorded, so a later upgrade does not add it back.
                    let mut retired = BTreeSet::new();
                    for event in entries.iter().filter(|e| {
                        self.version.is_some()
                            && is_planned_event(e)
                            && !events.contains(&e.as_str())
                    }) {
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
                    if !retired.is_empty() {
                        self.retire(&mut doc, &mut file.edits, |event| retired.contains(event))?;
                    }
                    entries.retain(|e| !retired.contains(e));
                    entries.extend(added.iter().map(|&e| e.to_owned()));
                }
                Some(doc.into_string())
            }
        };
        let hook_form = if entries.is_empty() {
            None
        } else if action == Action::Repair && self.version.is_none() {
            marker.hook_form
        } else {
            Some(form)
        };
        let mut new_marker = TargetMarker {
            entries,
            hook_form,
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

    /// A repair of `settings.json` may change only what is Nakama's: the [`OWNED_FIELDS`] of its
    /// handlers, and its whole groups, which a repair adds for a hook a newer Claude Code has and
    /// retires for one an older version lacks (INS-8). With those taken out ([`without_nakama`]),
    /// the file before and after must hold the same JSON.
    ///
    /// The repair plan already edits only those, so this is a last guard against a planning bug,
    /// not a detector of outside changes: it compares the plan's own before and after. What
    /// protects the user's edits to the file is the plan itself (Nakama's entries only, entries
    /// the user removed left out), the strict JSON parse, and the check right before the rename
    /// that the file is still as the plan read it.
    fn check_repair(&self, change: &FileChange) -> Result<(), InstallError> {
        if change.path != self.settings {
            return Ok(());
        }
        let unexpected = |reason: &str| InstallError::Unexpected {
            path: self.settings.clone(),
            reason: reason.to_owned(),
        };
        let users = |text: Option<&str>| -> Result<Option<Value>, InstallError> {
            text.map(|text| {
                serde_json::from_str(text)
                    .map(without_nakama)
                    .map_err(|_| unexpected("it is not JSON"))
            })
            .transpose()
        };
        if users(change.before.as_deref())? == users(change.after.as_deref())? {
            Ok(())
        } else {
            Err(unexpected(
                "the repair would change settings that are not Nakama's hooks",
            ))
        }
    }
}
