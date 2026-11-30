//! Claude Code's managed settings (PRD 05 FR-7, INS-5): whether a policy, or the user's own
//! settings, keep hooks from running, so Connect says so instead of pretending to work.
//!
//! Read only: nothing here writes, and nothing else in the installer touches these files.
//!
//! # Sources
//!
//! As Claude Code's documentation describes them (<https://code.claude.com/docs/en/managed-settings>,
//! "How Claude Code combines managed sources"), highest priority first:
//!
//! 1. **Remote** (server-managed settings), as Claude Code caches them in its config directory:
//!    `remote-settings.json` ("Invalid entries in delivered settings",
//!    <https://code.claude.com/docs/en/server-managed-settings>). Cached settings apply at startup.
//! 2. **MDM**: the `com.anthropic.claudecode` managed preferences domain, a plist macOS keeps in
//!    `/Library/Managed Preferences/` (device-wide) and `/Library/Managed Preferences/<user>/`
//!    (per user, which wins). The docs name the domain only; those two paths are where macOS
//!    stores managed preferences.
//! 3. **Files**: `managed-settings.json` in `/Library/Application Support/ClaudeCode/`, then every
//!    `*.json` in `managed-settings.d/` there, in alphabetical order ("Split a file-based policy
//!    across teams"): a later single value replaces an earlier one, objects merge key by key,
//!    lists are combined. Hidden and non-`.json` files are ignored.
//!
//! By default the highest source that holds any key is the policy, and the others are ignored
//! (`managedSourcesBehavior: "first-wins"`). When that source sets `managedSourcesBehavior` to
//! `"merge"`, a lock such as `allowManagedHooksOnly` takes the strictest value any source sets.
//!
//! # Keys
//!
//! - `allowManagedHooksOnly` (managed only): "Your user, project, local, and plugin hooks are
//!   blocked" (<https://code.claude.com/docs/en/hooks>, "Hook locations"). Nakama's hooks are user
//!   hooks, so they never run.
//! - `disableAllHooks`: turns off "hooks, a custom status line, and a custom `@` file suggestion
//!   command at once" (<https://code.claude.com/docs/en/settings-reference>). Set by a policy, or
//!   in the user's own `~/.claude/settings.json` (where a managed value of it wins, as managed
//!   settings outrank user settings). Only a JSON `true` counts: Claude Code drops an invalid
//!   value, "even a quoted Boolean".
//!
//! A project's `.claude/settings.json` can also set `disableAllHooks`; Nakama cannot know every
//! project, so that case is not reported.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use super::files;
use super::paths::Paths;

/// The key that keeps every hook but the managed ones from running.
pub const MANAGED_HOOKS_ONLY: &str = "allowManagedHooksOnly";

/// The key that turns every hook off.
pub const DISABLE_ALL_HOOKS: &str = "disableAllHooks";

/// The key that makes managed sources merge instead of the highest one winning.
const SOURCES_BEHAVIOR: &str = "managedSourcesBehavior";

/// Why Claude Code would not run Nakama's hooks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum HookBlock {
    /// A policy sets `allowManagedHooksOnly`: only the organization's hooks run.
    ManagedHooksOnly { source: PathBuf },
    /// A policy sets `disableAllHooks`.
    DisabledByPolicy { source: PathBuf },
    /// The user's own `settings.json` sets `disableAllHooks`.
    DisabledByUser { source: PathBuf },
}

impl HookBlock {
    /// The file that sets it.
    #[must_use]
    pub fn source(&self) -> &Path {
        match self {
            Self::ManagedHooksOnly { source }
            | Self::DisabledByPolicy { source }
            | Self::DisabledByUser { source } => source,
        }
    }
}

impl std::fmt::Display for HookBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let source = self.source().display();
        match self {
            Self::ManagedHooksOnly { .. } => write!(
                f,
                "Claude Code is managed: {source} sets {MANAGED_HOOKS_ONLY}, so only hooks your \
                 organization deploys run"
            ),
            Self::DisabledByPolicy { .. } => write!(
                f,
                "Claude Code is managed: {source} sets {DISABLE_ALL_HOOKS}, so no hooks run"
            ),
            Self::DisabledByUser { .. } => write!(
                f,
                "{source} sets {DISABLE_ALL_HOOKS}, so Claude Code runs no hooks"
            ),
        }
    }
}

/// What the managed and user settings say about hooks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookPolicy {
    /// Why Nakama's hooks would not run; empty when they would.
    pub blocks: Vec<HookBlock>,
    /// Files that exist but could not be read or are not settings, with why. Claude Code would
    /// not apply them either, so they block nothing; they are logged.
    pub unreadable: Vec<(PathBuf, String)>,
}

impl HookPolicy {
    /// Whether Nakama's hooks would run.
    #[must_use]
    pub fn allows_hooks(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// Where Claude Code's managed settings and the user's settings are, read only.
#[derive(Debug, Clone)]
pub struct ManagedSettings {
    remote: PathBuf,
    preferences: Vec<PathBuf>,
    dir: PathBuf,
    user: PathBuf,
}

/// One managed source's settings, and which file each top-level key came from.
#[derive(Debug, Default)]
struct Source {
    settings: Map<String, Value>,
    origin: BTreeMap<String, PathBuf>,
}

impl Source {
    /// Merges `settings` from `path` over this source's, as Claude Code merges one source's
    /// files.
    fn merge(&mut self, path: &Path, settings: Map<String, Value>) {
        for (key, value) in settings {
            self.origin.insert(key.clone(), path.to_owned());
            match self.settings.get_mut(&key) {
                Some(old) => merge_value(old, value),
                None => {
                    self.settings.insert(key, value);
                }
            }
        }
    }

    fn is_true(&self, key: &str) -> Option<&Path> {
        (self.settings.get(key) == Some(&Value::Bool(true)))
            .then(|| self.origin.get(key).map(PathBuf::as_path))
            .flatten()
    }
}

/// `over` merged into `base`: objects key by key, lists combined without duplicates, anything
/// else replaced.
fn merge_value(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(old) => merge_value(old, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (Value::Array(base), Value::Array(over)) => {
            for value in over {
                if !base.contains(&value) {
                    base.push(value);
                }
            }
        }
        (base, over) => *base = over,
    }
}

impl ManagedSettings {
    /// The sources for `paths`.
    #[must_use]
    pub fn new(paths: &Paths) -> Self {
        Self {
            remote: paths.claude_config_dir.join("remote-settings.json"),
            preferences: paths.managed_preferences.clone(),
            dir: paths.managed_dir.clone(),
            user: paths.claude_settings(),
        }
    }

    /// Reads every source and says whether Nakama's hooks would run. Writes nothing.
    #[must_use]
    pub fn hook_policy(&self) -> HookPolicy {
        let mut unreadable = Vec::new();
        let sources = [self.remote(&mut unreadable), self.mdm(&mut unreadable), {
            self.files(&mut unreadable)
        }];
        let sources: Vec<Source> = sources
            .into_iter()
            .filter(|s| !s.settings.is_empty())
            .collect();
        // The highest source that holds any key decides, and whether the others merge.
        let merge = sources.first().is_some_and(|s| {
            s.settings.get(SOURCES_BEHAVIOR).and_then(Value::as_str) == Some("merge")
        });
        let applied = if merge {
            &sources[..]
        } else {
            sources.get(..1).unwrap_or_default()
        };

        let mut blocks = Vec::new();
        // A lock: the strictest value of any applied source.
        if let Some(source) = applied.iter().find_map(|s| s.is_true(MANAGED_HOOKS_ONLY)) {
            blocks.push(HookBlock::ManagedHooksOnly {
                source: source.to_owned(),
            });
        }
        // A single value: the highest applied source that sets a valid one.
        let managed_disable =
            applied
                .iter()
                .find_map(|s| match s.settings.get(DISABLE_ALL_HOOKS) {
                    Some(Value::Bool(value)) => Some((*value, s.origin.get(DISABLE_ALL_HOOKS)?)),
                    _ => None,
                });
        match managed_disable {
            Some((true, source)) => blocks.push(HookBlock::DisabledByPolicy {
                source: source.clone(),
            }),
            // A managed value outranks the user's.
            Some((false, _)) => {}
            None => {
                if let Some(user) = read_json(&self.user, &mut unreadable)
                    && user.get(DISABLE_ALL_HOOKS) == Some(&Value::Bool(true))
                {
                    blocks.push(HookBlock::DisabledByUser {
                        source: self.user.clone(),
                    });
                }
            }
        }
        for (path, why) in &unreadable {
            tracing::warn!(path = %path.display(), why, "could not read a Claude Code settings file");
        }
        HookPolicy { blocks, unreadable }
    }

    fn remote(&self, unreadable: &mut Vec<(PathBuf, String)>) -> Source {
        let mut source = Source::default();
        if let Some(settings) = read_json(&self.remote, unreadable) {
            source.merge(&self.remote, settings);
        }
        source
    }

    /// The managed preferences, device-wide first, so a per-user value wins.
    fn mdm(&self, unreadable: &mut Vec<(PathBuf, String)>) -> Source {
        let mut source = Source::default();
        for path in self.preferences.iter().rev() {
            if let Some(settings) = read_plist(path, unreadable) {
                source.merge(path, settings);
            }
        }
        source
    }

    /// `managed-settings.json`, then `managed-settings.d/*.json` in alphabetical order.
    fn files(&self, unreadable: &mut Vec<(PathBuf, String)>) -> Source {
        let mut source = Source::default();
        let main = self.dir.join("managed-settings.json");
        let mut paths = vec![main];
        if let Ok(entries) = std::fs::read_dir(self.dir.join("managed-settings.d")) {
            let mut drop_ins: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    !name.starts_with('.') && path.extension().is_some_and(|e| e == "json")
                })
                .collect();
            drop_ins.sort();
            paths.extend(drop_ins);
        }
        for path in paths {
            if let Some(settings) = read_json(&path, unreadable) {
                source.merge(&path, settings);
            }
        }
        source
    }
}

/// The JSON object in `path`; `None` when there is no file, or it is not one (then noted in
/// `unreadable`).
fn read_json(path: &Path, unreadable: &mut Vec<(PathBuf, String)>) -> Option<Map<String, Value>> {
    let bytes = read(path, unreadable)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(settings)) => Some(settings),
        Ok(_) => {
            unreadable.push((path.to_owned(), "not a JSON object".to_owned()));
            None
        }
        Err(error) => {
            unreadable.push((path.to_owned(), error.to_string()));
            None
        }
    }
}

/// The dictionary in the plist at `path` (XML or binary), as JSON.
fn read_plist(path: &Path, unreadable: &mut Vec<(PathBuf, String)>) -> Option<Map<String, Value>> {
    let bytes = read(path, unreadable)?;
    match plist::Value::from_reader(std::io::Cursor::new(bytes)) {
        Ok(plist::Value::Dictionary(dict)) => Some(
            dict.into_iter()
                .map(|(key, value)| (key, plist_to_json(value)))
                .collect(),
        ),
        Ok(_) => {
            unreadable.push((path.to_owned(), "not a dictionary".to_owned()));
            None
        }
        Err(error) => {
            unreadable.push((path.to_owned(), error.to_string()));
            None
        }
    }
}

fn read(path: &Path, unreadable: &mut Vec<(PathBuf, String)>) -> Option<Vec<u8>> {
    match files::read(path) {
        Ok(snapshot) => snapshot.bytes,
        Err(error) => {
            unreadable.push((path.to_owned(), error.to_string()));
            None
        }
    }
}

/// A plist value as JSON, as Claude Code reads one ("nested settings as dictionaries and lists as
/// plist arrays").
fn plist_to_json(value: plist::Value) -> Value {
    match value {
        plist::Value::Dictionary(dict) => Value::Object(
            dict.into_iter()
                .map(|(key, value)| (key, plist_to_json(value)))
                .collect(),
        ),
        plist::Value::Array(items) => Value::Array(items.into_iter().map(plist_to_json).collect()),
        plist::Value::Boolean(value) => Value::Bool(value),
        plist::Value::String(value) => Value::String(value),
        plist::Value::Integer(value) => value
            .as_signed()
            .map(Value::from)
            .or_else(|| value.as_unsigned().map(Value::from))
            .unwrap_or(Value::Null),
        plist::Value::Real(value) => {
            serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
        }
        // Dates, data and UIDs are not settings values Nakama reads.
        _ => Value::Null,
    }
}
