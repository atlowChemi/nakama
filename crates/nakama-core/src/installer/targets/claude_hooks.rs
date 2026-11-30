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
//! Nakama's handlers are found per handler, by the guard's path suffix (INS-P1): a group whose
//! every handler is Nakama's is Nakama's group; a Nakama handler the user moved into a group of
//! their own is left there by Connect and taken out alone by Disconnect.
//!
//! Connect and repair keep Nakama's entries current field by field: only `type`, `command`,
//! `args` and `async` are Nakama's, so a `matcher` or `timeout` the user added stays. With an
//! unknown version, an installed entry keeps its form (PRD 05 FR-11a); the form Connect used is
//! recorded in the marker for entries added later.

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

/// The hook events Nakama installs: every hook in PRD 04's mapping table. The additional hooks
/// there (`Elicitation`, `PostToolBatch`, …) wait for HKH-P1b to confirm them, and INS-8 adds them
/// per version; until then a development build can install them for a capture
/// ([`PROBE_EXTRA_EVENTS`]).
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

/// Hook events a development build also installs for a probe capture (HKH-P1b), when the app is
/// started with `NAKAMA_PROBE_EXTRA_HOOKS=1`. The helper maps none of them: it only lets the debug
/// capture record them. None is in the shared async rule, so they are installed sync, the safe
/// default (several can return a decision, and a sync hook is not cancelled as the session ends).
/// A Connect without the switch removes them; Repair leaves them as they are either way. Release
/// builds have no such list.
#[cfg(debug_assertions)]
pub const PROBE_EXTRA_EVENTS: &[&str] = &[
    "Elicitation",
    "ElicitationResult",
    "PostToolBatch",
    "PreCompact",
    "PostCompact",
    "SubagentStart",
    "SubagentStop",
];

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
/// version. INS-8 builds the full version-aware plan on this.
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

/// `settings` without what is Nakama's: the [`OWNED_FIELDS`] of every Nakama handler, on any
/// event. What is left is the user's, which a repair must leave exactly as it is. Positions stay,
/// so a handler that moved, or a user's handler that changed, still shows.
#[must_use]
pub fn without_owned_fields(mut settings: Value) -> Value {
    let groups = settings
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|events| events.values_mut())
        .filter_map(Value::as_array_mut)
        .flatten();
    for group in groups {
        let handlers = group
            .get_mut("hooks")
            .and_then(Value::as_array_mut)
            .into_iter()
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

    /// The target for `paths` and the installed Claude Code `version`, `None` when it cannot be
    /// read ([`hook_form`]).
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

    /// The events Connect installs and Repair keeps: [`EVENTS`], and in a development build with
    /// the probe switch, [`PROBE_EXTRA_EVENTS`].
    #[cfg_attr(not(debug_assertions), allow(clippy::unused_self))]
    fn events(&self) -> Vec<&'static str> {
        #[cfg(debug_assertions)]
        if self.probe_extra_hooks {
            return EVENTS.iter().chain(PROBE_EXTRA_EVENTS).copied().collect();
        }
        EVENTS.to_vec()
    }

    /// The form the version calls for; `None` when the version is unknown.
    fn known_form(&self) -> Option<HookForm> {
        self.version.map(|version| hook_form(Some(version)))
    }

    fn parse(&self, text: &str) -> Result<Document, InstallError> {
        Document::parse(text, Dialect::Json).map_err(|e| InstallError::parse(&self.settings, e))
    }

    /// Adds or updates Nakama's group for every event of [`events`](Self::events); `restore` also
    /// adds the groups the user removed (Connect), otherwise those are reported (Repair). New
    /// groups are written in `new_form`. A Connect also removes Nakama's entries on every other
    /// event (the probe's extra hooks after a Connect without the switch); a Repair leaves them.
    fn connect(
        &self,
        doc: &mut Document,
        edits: &mut EditMarker,
        entries: &[String],
        restore: bool,
        new_form: HookForm,
        findings: &mut Vec<Finding>,
    ) -> Result<(), InstallError> {
        let edit = || InstallError::edit(&self.settings);
        let hooks = JsonPath::keys(["hooks"]);
        let events = self.events();
        for &event in &events {
            let array = hooks.key(event);
            let groups = match doc.value(&array).map_err(edit())? {
                Some(Value::Array(groups)) => groups,
                _ => Vec::new(),
            };
            if let Some(i) = groups.iter().position(is_nakama_group) {
                let handlers = groups[i]["hooks"].as_array().cloned().unwrap_or_default();
                for (j, current) in handlers.iter().enumerate() {
                    // With an unknown version an installed handler keeps its form (FR-11a).
                    let form = self.known_form().unwrap_or_else(|| form_of(current));
                    let want = serde_json::to_value(handler(&self.guard, event, form))
                        .expect("a hook handler serializes");
                    let path = array.index(i).key("hooks").index(j);
                    update_owned_fields(doc, &path, current, &want, edits).map_err(edit())?;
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
            } else if entries.iter().any(|e| e == event) {
                findings.push(Finding::RemovedByUser {
                    target: Self::ID,
                    entry: event.to_owned(),
                });
            }
        }
        if restore {
            self.remove_nakama(doc, edits, &events)?;
            doc.prune_created(edits).map_err(edit())?;
            // What Nakama recorded under an event it no longer installs is no longer Nakama's:
            // forgotten, a key the user writes there later survives a Disconnect.
            let stale: Vec<JsonPath> = edits
                .paths()
                .filter_map(|path| match path.segments() {
                    [Segment::Key(root), Segment::Key(event), ..]
                        if root == "hooks" && !events.contains(&event.as_str()) =>
                    {
                        Some(hooks.key(event))
                    }
                    _ => None,
                })
                .collect();
            for path in stale {
                edits.forget_under(&path);
            }
        }
        Ok(())
    }

    /// Removes every Nakama group and handler, on any event, then the keys Nakama created.
    fn disconnect(&self, doc: &mut Document, edits: &EditMarker) -> Result<(), InstallError> {
        self.remove_nakama(doc, edits, &[])?;
        doc.prune_created(edits)
            .map_err(InstallError::edit(&self.settings))
    }

    /// Removes every Nakama group and handler on each event not in `keep`.
    fn remove_nakama(
        &self,
        doc: &mut Document,
        edits: &EditMarker,
        keep: &[&str],
    ) -> Result<(), InstallError> {
        let edit = || InstallError::edit(&self.settings);
        let hooks = JsonPath::keys(["hooks"]);
        if let Some(Value::Object(events)) = doc.value(&hooks).map_err(edit())? {
            for event in events
                .keys()
                .filter(|event| !keep.contains(&event.as_str()))
            {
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
        let mut entries: Vec<String> = marker.entries.iter().cloned().collect();
        // The form for groups added now: the version's, else the one recorded at the last
        // Connect, else the one that works everywhere.
        let form = self
            .known_form()
            .or(marker.hook_form)
            .unwrap_or_else(|| hook_form(None));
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
                self.connect(
                    &mut doc,
                    &mut file.edits,
                    &entries,
                    restore,
                    form,
                    &mut findings,
                )?;
                if restore {
                    file.created |= text.is_none();
                    entries = self.events().into_iter().map(str::to_owned).collect();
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
            entries: entries.into_iter().collect(),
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

    /// A repair of `settings.json` may change only the [`OWNED_FIELDS`] of Nakama's handlers:
    /// with those taken out, the file before and after must hold the same JSON.
    ///
    /// The repair plan already edits only those fields, so this is a last guard against a
    /// planning bug, not a detector of outside changes: it compares the plan's own before and
    /// after. What protects the user's edits to the file is the plan itself (owned fields only,
    /// entries the user removed left out), the strict JSON parse, and the check right before the
    /// rename that the file is still as the plan read it.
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
                    .map(without_owned_fields)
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
