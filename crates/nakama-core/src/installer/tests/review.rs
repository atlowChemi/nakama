//! Fixes from the review of INS-2: the hook form with an unknown version (PRD 05 FR-11a), the
//! user's own fields on Nakama's entries, two targets editing one file, and Disconnect after
//! Claude Code rewrote the file (Q38).

use serde_json::{Value, json};

use super::super::json_edit::{Dialect, Document, JsonPath};
use super::super::targets::claude_hooks::is_nakama_group;
use super::super::{
    Action, ClaudeCodeVersion, ClaudeHooksTarget, Detection, GuardTarget, HookForm, InstallError,
    Integration, MarkerStore, Purpose, Target, TargetId, TargetMarker, TargetPlan, TargetState,
    Workspace,
};
use super::{Home, fixture, round_trip_fixtures, run};

const OLD: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 120);
const NEW: ClaudeCodeVersion = ClaudeCodeVersion::new(2, 1, 322);

fn settings(home: &Home) -> Value {
    serde_json::from_str(&home.read_settings()).unwrap()
}

fn nakama_group(home: &Home, event: &str) -> Value {
    settings(home)["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| is_nakama_group(g))
        .unwrap_or_else(|| panic!("no Nakama group for {event}"))
        .clone()
}

fn marker(home: &Home) -> TargetMarker {
    MarkerStore::new(home.paths.markers_dir())
        .load(ClaudeHooksTarget::ID)
        .unwrap()
}

fn unknown_version(home: &Home) -> Integration {
    Integration::claude_code(&home.paths, None)
}

/// FR-11a: with the version unreadable, entries installed for a known version stay as they are,
/// in either form.
#[test]
fn an_unknown_version_changes_nothing_installed() {
    for version in [OLD, NEW] {
        let home = Home::new();
        home.write_settings(&fixture("user-hooks.json"));
        run(&home.claude_code_at(version), Action::Connect);
        let connected = home.read_settings();
        let integration = unknown_version(&home);
        let states: Vec<_> = integration
            .verify()
            .targets
            .into_iter()
            .map(|t| t.state)
            .collect();
        assert_eq!(
            states,
            [TargetState::Connected, TargetState::Connected],
            "{version:?}"
        );
        assert!(integration.repair().unwrap().is_empty(), "{version:?}");
        assert!(
            integration.plan(Action::Connect).unwrap().is_empty(),
            "{version:?}"
        );
        assert_eq!(home.read_settings(), connected);
    }
}

/// A fresh Connect with the version unreadable writes shell form, which every version runs, and
/// records it; once the version is known, Connect moves to its form and records that.
#[test]
fn a_fresh_connect_with_an_unknown_version_uses_shell_form() {
    let home = Home::new();
    run(&unknown_version(&home), Action::Connect);
    assert!(
        nakama_group(&home, "Stop")["hooks"][0]
            .get("args")
            .is_none()
    );
    assert_eq!(marker(&home).hook_form, Some(HookForm::Shell));

    run(&home.claude_code_at(NEW), Action::Connect);
    assert_eq!(
        nakama_group(&home, "Stop")["hooks"][0]["args"],
        json!(["Stop"])
    );
    assert_eq!(marker(&home).hook_form, Some(HookForm::Exec));
}

/// With the version unreadable, an entry Connect adds back uses the recorded form, so it matches
/// the others.
#[test]
fn an_entry_added_with_an_unknown_version_uses_the_recorded_form() {
    let home = Home::new();
    run(&home.claude_code_at(NEW), Action::Connect);
    let mut value = settings(&home);
    value["hooks"]["Stop"]
        .as_array_mut()
        .unwrap()
        .retain(|g| !is_nakama_group(g));
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
    run(&unknown_version(&home), Action::Connect);
    assert_eq!(
        nakama_group(&home, "Stop")["hooks"][0]["args"],
        json!(["Stop"])
    );
    assert_eq!(marker(&home).hook_form, Some(HookForm::Exec));
}

/// Only `type`, `command`, `args` and `async` are Nakama's: a `matcher` on its group and a
/// `timeout` on its handler survive verify, repair, a path change and a form change.
#[test]
fn the_users_fields_on_nakamas_entries_stay() {
    let home = Home::new();
    run(&home.claude_code_at(OLD), Action::Connect);
    let mut value = settings(&home);
    let group = value["hooks"]["PreToolUse"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| is_nakama_group(g))
        .unwrap();
    group["matcher"] = json!("Bash");
    group["hooks"][0]["timeout"] = json!(5);
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
    let edited = home.read_settings();

    let old = home.claude_code_at(OLD);
    assert_eq!(old.verify().targets[1].state, TargetState::Connected);
    assert!(old.repair().unwrap().is_empty());
    assert_eq!(home.read_settings(), edited);

    // A stale path (another home) and then a new form: only Nakama's fields change.
    let guard = home.paths.guard().to_string_lossy().into_owned();
    home.write_settings(&edited.replace(&guard, "/Users/old/.nakama/bin/nakama-hook"));
    old.repair().unwrap();
    run(&home.claude_code_at(NEW), Action::Connect);
    let group = nakama_group(&home, "PreToolUse");
    assert_eq!(group["matcher"], json!("Bash"));
    assert_eq!(
        group["hooks"][0],
        json!({"type": "command", "command": guard, "args": ["PreToolUse"], "async": true, "timeout": 5})
    );
}

/// A stand-in for PRD 10's status line target: a second target in `settings.json`.
struct StatusLine {
    settings: std::path::PathBuf,
}

impl StatusLine {
    const ID: TargetId = TargetId("test-status-line");
}

impl Target for StatusLine {
    fn id(&self) -> TargetId {
        Self::ID
    }

    fn detect(&self) -> Detection {
        Detection { installed: true }
    }

    fn plan(
        &self,
        action: Action,
        marker: &TargetMarker,
        files: &mut Workspace,
    ) -> Result<TargetPlan, InstallError> {
        let text = files.text(&self.settings)?.unwrap_or("{}\n").to_owned();
        let mode = files.mode(&self.settings)?.unwrap_or(0o644);
        let mut doc = Document::parse(text, Dialect::Json).unwrap();
        let mut file = marker.file(&self.settings);
        let line = JsonPath::keys(["statusLine"]);
        let mut new_marker = TargetMarker::default();
        if action == Action::Disconnect {
            doc.remove(&line, &file.edits).unwrap();
        } else {
            if doc.value(&line).unwrap().is_none() {
                let entry = json!({"type": "command", "command": "echo hi"});
                doc.insert_member(&JsonPath::root(), "statusLine", &entry, &mut file.edits)
                    .unwrap();
            }
            new_marker.entries.insert("statusLine".to_owned());
            new_marker.files.insert(self.settings.clone(), file);
        }
        files.write(
            &self.settings,
            Self::ID,
            Purpose::Hooks,
            Some(doc.into_string()),
            mode,
        )?;
        Ok(TargetPlan {
            marker: new_marker,
            findings: Vec::new(),
        })
    }
}

/// Two targets editing one file make one change with one diff, and the file gets both edits.
#[test]
fn two_targets_on_one_file_build_one_change() {
    let home = Home::new();
    let original = fixture("four-spaces.json");
    home.write_settings(&original);
    let integration = Integration::new(
        "Claude Code",
        vec![
            Box::new(GuardTarget::new(
                home.paths.guard(),
                home.paths.helper.clone(),
            )),
            Box::new(ClaudeHooksTarget::new(&home.paths, Some(NEW))),
            Box::new(StatusLine {
                settings: home.settings(),
            }),
        ],
        MarkerStore::new(home.paths.markers_dir()),
    );
    let plan = run(&integration, Action::Connect);
    assert_eq!(plan.changes.len(), 2);
    let change = &plan.changes[1];
    assert_eq!(change.path, home.settings());
    assert_eq!(change.targets, [ClaudeHooksTarget::ID, StatusLine::ID]);
    assert_eq!(change.diff().new_text(), home.read_settings());
    let value = settings(&home);
    assert!(
        value["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .iter()
            .any(is_nakama_group)
    );
    assert_eq!(value["statusLine"]["command"], json!("echo hi"));
    assert!(integration.plan(Action::Connect).unwrap().is_empty());
    assert!(
        integration
            .verify()
            .targets
            .iter()
            .all(|t| t.state == TargetState::Connected)
    );

    run(&integration, Action::Disconnect);
    assert_eq!(home.read_settings(), original);
}

/// Q38: after Claude Code rewrites the file (as `JSON.stringify(value, null, 2)` plus a newline,
/// keys reordered), Disconnect removes Nakama's entries and nothing else.
#[test]
fn disconnect_after_claude_code_rewrote_the_file() {
    for (name, text) in round_trip_fixtures() {
        let home = Home::new();
        home.write_settings(&text);
        run(&home.claude_code(), Action::Connect);
        let rewritten = format!("{:#}\n", settings(&home));
        home.write_settings(&rewritten);
        run(&home.claude_code(), Action::Disconnect);
        let after = home.read_settings();
        assert!(!after.contains("nakama-hook"), "{name}");
        let original: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(settings(&home), original, "{name}");
        // The rest of the file is Claude Code's layout, not the original's.
        assert!(after.ends_with("}\n"), "{name}");
    }
}
