//! The version-aware hook plan (INS-8, PRD 05 FR-11a): which hooks a version gets, an upgrade
//! that adds hooks, a downgrade that retires them, an unknown version that changes nothing, and
//! Connect and Disconnect giving back the original bytes through all of it.

use std::collections::BTreeSet;

use serde_json::Value;

use super::super::targets::claude_hooks::{
    ADDITIONAL_EVENTS, ASYNC_SINCE, EVENTS, EXEC_FORM_SINCE, Evidence, FIRST_VERSIONS,
    first_version, is_nakama_group, planned_events, runs_async, without_nakama,
};
use super::super::{
    Action, ClaudeCodeVersion, ClaudeHooksTarget, Finding, Integration, MarkerStore, Plan,
    TargetMarker, TargetState,
};
use super::{Home, fixture, round_trip_fixtures, run};

const fn v(major: u32, minor: u32, patch: u32) -> ClaudeCodeVersion {
    ClaudeCodeVersion::new(major, minor, patch)
}

/// Desktop's bundled version in HKH-P1b, and the terminal's the same day.
const DESKTOP: ClaudeCodeVersion = v(2, 1, 331);
const TERMINAL: ClaudeCodeVersion = v(2, 1, 332);
/// Has `SubagentStart` but not `Elicitation`, `StopFailure` or `PostToolUseFailure`.
const BEFORE_ELICITATION: ClaudeCodeVersion = v(2, 1, 70);

fn settings(home: &Home) -> Value {
    serde_json::from_str(&home.read_settings()).unwrap()
}

fn nakama_groups(value: &Value, event: &str) -> usize {
    value["hooks"][event].as_array().map_or(0, |groups| {
        groups.iter().filter(|g| is_nakama_group(g)).count()
    })
}

/// The events with a Nakama group in the settings file.
fn installed(home: &Home) -> BTreeSet<String> {
    settings(home)["hooks"]
        .as_object()
        .map(|events| {
            events
                .keys()
                .filter(|event| nakama_groups(&settings(home), event) == 1)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn marker(home: &Home) -> TargetMarker {
    MarkerStore::new(home.paths.markers_dir())
        .load(ClaudeHooksTarget::ID)
        .unwrap()
}

fn set(events: &[&str]) -> BTreeSet<String> {
    events.iter().map(|&e| e.to_owned()).collect()
}

fn hooks_diff(plan: &Plan, home: &Home) -> String {
    plan.changes
        .iter()
        .find(|change| change.path == home.settings())
        .map(|change| change.diff().new_text())
        .unwrap_or_default()
}

fn states(integration: &Integration) -> Vec<TargetState> {
    integration
        .verify()
        .targets
        .into_iter()
        .map(|t| t.state)
        .collect()
}

/// Every event Nakama installs has a first version, and every additional one runs `async`: the
/// helper never decides for it, and none fires as a session ends.
#[test]
fn every_planned_event_has_a_first_version() {
    for &event in EVENTS.iter().chain(ADDITIONAL_EVENTS) {
        assert!(first_version(event).is_some(), "{event}");
        assert_eq!(
            FIRST_VERSIONS.iter().filter(|f| f.name == event).count(),
            1,
            "{event}"
        );
    }
    for &event in ADDITIONAL_EVENTS {
        assert!(runs_async(event), "{event}");
    }
    // A first version no changelog entry states is marked, so it is not mistaken for a fact.
    let guessed: Vec<_> = FIRST_VERSIONS
        .iter()
        .filter(|f| f.evidence == Evidence::FirstMentioned)
        .map(|f| f.name)
        .collect();
    assert_eq!(guessed, ["PostToolUseFailure"]);
    assert_eq!(ASYNC_SINCE.evidence, Evidence::FirstMentioned);
}

/// The hooks each version gets, in install order.
#[test]
fn the_event_set_follows_the_version() {
    let table: [(Option<ClaudeCodeVersion>, &[&str]); 7] = [
        // Unknown: Nakama's own hooks, as before INS-8.
        (None, EVENTS),
        (
            Some(v(1, 0, 38)),
            &["PreToolUse", "PostToolUse", "Notification", "Stop"],
        ),
        (
            Some(v(2, 0, 44)),
            &[
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "Notification",
                "Stop",
                "SessionEnd",
                "SubagentStart",
                "SubagentStop",
            ],
        ),
        (
            Some(BEFORE_ELICITATION),
            &[
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "PermissionRequest",
                "Notification",
                "Stop",
                "SessionEnd",
                "SubagentStart",
                "SubagentStop",
            ],
        ),
        (
            Some(v(2, 1, 76)),
            &[
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "PermissionRequest",
                "Notification",
                "Stop",
                "SessionEnd",
                "Elicitation",
                "ElicitationResult",
                "SubagentStart",
                "SubagentStop",
            ],
        ),
        (
            Some(v(2, 1, 118)),
            &[
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "PermissionRequest",
                "Notification",
                "Stop",
                "StopFailure",
                "SessionEnd",
                "Elicitation",
                "ElicitationResult",
                "SubagentStart",
                "SubagentStop",
            ],
        ),
        (
            Some(DESKTOP),
            &[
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
                "Elicitation",
                "ElicitationResult",
                "SubagentStart",
                "SubagentStop",
            ],
        ),
    ];
    for (version, want) in table {
        assert_eq!(planned_events(version), want, "{version:?}");
    }
    assert_eq!(
        planned_events(Some(v(3, 0, 0))),
        planned_events(Some(DESKTOP))
    );
    // Older than the first hooks: none.
    assert!(planned_events(Some(v(1, 0, 37))).is_empty());
}

/// Connect installs exactly the version's hooks, and the review shows only those.
#[test]
fn connect_installs_and_shows_only_the_planned_hooks() {
    for version in [
        BEFORE_ELICITATION,
        v(2, 1, 118),
        DESKTOP,
        v(2, 1, 20),
        v(2, 0, 44),
    ] {
        let home = Home::new();
        home.write_settings("{}\n");
        let integration = home.claude_code_at(version);
        let plan = integration.plan(Action::Connect).unwrap();
        let diff = hooks_diff(&plan, &home);
        let planned = planned_events(Some(version));
        for &event in EVENTS.iter().chain(ADDITIONAL_EVENTS) {
            assert_eq!(
                diff.contains(&format!("\"{event}\"")),
                planned.contains(&event),
                "{version:?} {event}"
            );
        }
        integration.apply(&plan).unwrap();
        assert_eq!(installed(&home), set(&planned), "{version:?}");
        assert_eq!(marker(&home).entries, set(&planned), "{version:?}");
        assert_eq!(
            states(&integration),
            [TargetState::Connected, TargetState::Connected],
            "{version:?}"
        );
    }
}

/// Exec form from 2.1.139; `async` only from the first version known to run it, sync before.
#[test]
fn the_form_and_async_follow_the_version() {
    for (version, exec, any_async) in [
        (v(2, 1, 20), false, false),
        (ASYNC_SINCE.version, false, true),
        (EXEC_FORM_SINCE, true, true),
        (TERMINAL, true, true),
    ] {
        let home = Home::new();
        run(&home.claude_code_at(version), Action::Connect);
        let value = settings(&home);
        for event in planned_events(Some(version)) {
            let group = value["hooks"][event]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| is_nakama_group(g))
                .unwrap();
            let handler = &group["hooks"][0];
            assert_eq!(handler.get("args").is_some(), exec, "{version:?} {event}");
            assert_eq!(
                handler.get("async").is_some(),
                any_async && runs_async(event),
                "{version:?} {event}"
            );
        }
    }
}

/// Claude Code updates: the launch check adds the hooks the new version has, never one the user
/// removed, and leaves everything else as it was.
#[test]
fn an_upgrade_adds_the_new_hooks() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    run(&home.claude_code_at(BEFORE_ELICITATION), Action::Connect);
    // The user removes Nakama's SubagentStart entry.
    let mut value = settings(&home);
    value["hooks"]["SubagentStart"]
        .as_array_mut()
        .unwrap()
        .retain(|g| !is_nakama_group(g));
    home.write_settings(&(serde_json::to_string_pretty(&value).unwrap() + "\n"));
    let before = settings(&home);

    let upgraded = home.claude_code_at(TERMINAL);
    assert_eq!(
        states(&upgraded),
        [TargetState::Connected, TargetState::NeedsRepair]
    );
    let launch = upgraded.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1, "settings.json only");

    let added = set(&[
        "PostToolUseFailure",
        "StopFailure",
        "Elicitation",
        "ElicitationResult",
    ]);
    let mut want = set(&planned_events(Some(TERMINAL)));
    want.remove("SubagentStart");
    assert_eq!(installed(&home), want);
    // The removed entry stays recorded as removed, and is reported.
    let mut entries = want.clone();
    entries.insert("SubagentStart".to_owned());
    assert_eq!(marker(&home).entries, entries);
    assert_eq!(
        launch.health.targets[1].findings,
        [Finding::RemovedByUser {
            target: ClaudeHooksTarget::ID,
            entry: "SubagentStart".to_owned(),
        }]
    );
    // Nothing but the new groups changed.
    let mut after = settings(&home);
    for event in &added {
        let groups = after["hooks"][event].as_array_mut().unwrap();
        groups.retain(|g| !is_nakama_group(g));
        if groups.is_empty() {
            after["hooks"].as_object_mut().unwrap().remove(event);
        }
    }
    // The form moved to exec; compare without Nakama's fields.
    assert_eq!(without_nakama(after), without_nakama(before));
    // A second launch has nothing to do; the removed entry is only reported.
    assert_eq!(
        states(&upgraded),
        [TargetState::Connected, TargetState::Connected]
    );
    let again = home.read_settings();
    let launch = upgraded.repair_on_launch();
    assert!(launch.repaired.is_empty(), "{:?}", launch.repaired);
    assert_eq!(home.read_settings(), again);
}

/// An upgrade never connects what is not connected.
#[test]
fn an_upgrade_adds_nothing_when_not_connected() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let before = home.read_settings();
    let integration = home.claude_code_at(TERMINAL);
    assert_eq!(
        states(&integration),
        [TargetState::NotConnected, TargetState::NotConnected]
    );
    let launch = integration.repair_on_launch();
    assert!(launch.repaired.is_empty());
    assert_eq!(home.read_settings(), before);
}

/// A downgrade (or Desktop bundling an older Claude Code than the terminal's) retires the hooks
/// the old version lacks, which before 2.1.101 would void the whole file, and leaves the user's
/// own hooks on those events.
#[test]
fn a_downgrade_retires_the_hooks_the_old_version_lacks() {
    let user_elicitation = r#"{
  "hooks": {
    "Elicitation": [
      { "hooks": [{ "type": "command", "command": "/usr/local/bin/my-elicitation" }] }
    ]
  }
}
"#;
    let home = Home::new();
    home.write_settings(user_elicitation);
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    assert_eq!(nakama_groups(&settings(&home), "Elicitation"), 1);

    let downgraded = home.claude_code_at(BEFORE_ELICITATION);
    assert_eq!(
        states(&downgraded),
        [TargetState::Connected, TargetState::NeedsRepair]
    );
    let launch = downgraded.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1);
    let planned = set(&planned_events(Some(BEFORE_ELICITATION)));
    assert_eq!(installed(&home), planned);
    assert_eq!(marker(&home).entries, planned);
    let value = settings(&home);
    assert_eq!(nakama_groups(&value, "Elicitation"), 0);
    assert_eq!(value["hooks"]["Elicitation"].as_array().unwrap().len(), 1);
    assert!(value["hooks"].get("ElicitationResult").is_none());
    assert!(value["hooks"].get("StopFailure").is_none());
    assert!(launch.health.targets[1].findings.is_empty());
    // The marker forgot the keys it created under the retired hooks.
    let recorded: Vec<_> = marker(&home)
        .files
        .values()
        .flat_map(|file| file.edits.paths().cloned().collect::<Vec<_>>())
        .collect();
    assert!(
        recorded
            .iter()
            .all(|path| !format!("{path:?}").contains("Elicitation")),
        "{recorded:?}"
    );
    assert_eq!(
        states(&downgraded),
        [TargetState::Connected, TargetState::Connected]
    );

    // Disconnect gives back the user's file exactly.
    run(&downgraded, Action::Disconnect);
    assert_eq!(home.read_settings(), user_elicitation);
}

/// A hook the user removed and that the old version lacks stays recorded, unreported while the
/// version lacks it, so the next upgrade does not add it back.
#[test]
fn a_hook_the_user_removed_stays_removed_through_a_downgrade() {
    let home = Home::new();
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    let mut value = settings(&home);
    value["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("ElicitationResult");
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());

    let launch = home.claude_code_at(BEFORE_ELICITATION).repair_on_launch();
    assert_eq!(launch.error, None);
    assert!(launch.health.targets[1].findings.is_empty());
    assert!(marker(&home).entries.contains("ElicitationResult"));

    let launch = home.claude_code_at(TERMINAL).repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(nakama_groups(&settings(&home), "Elicitation"), 1);
    assert_eq!(nakama_groups(&settings(&home), "ElicitationResult"), 0);
    assert_eq!(
        launch.health.targets[1].findings,
        [Finding::RemovedByUser {
            target: ClaudeHooksTarget::ID,
            entry: "ElicitationResult".to_owned(),
        }]
    );
}

/// FR-11a: when the version cannot be read, the hooks installed for a known version stay, the
/// additional ones included, and neither Repair nor Connect changes them.
#[test]
fn an_unknown_version_keeps_the_hooks_installed() {
    for version in [BEFORE_ELICITATION, TERMINAL] {
        let home = Home::new();
        home.write_settings(&fixture("user-hooks.json"));
        run(&home.claude_code_at(version), Action::Connect);
        let connected = home.read_settings();
        let unknown = Integration::claude_code(&home.paths, None);
        assert_eq!(
            states(&unknown),
            [TargetState::Connected, TargetState::Connected],
            "{version:?}"
        );
        assert!(unknown.repair().unwrap().is_empty(), "{version:?}");
        let plan = unknown.plan(Action::Connect).unwrap();
        assert!(plan.changes.is_empty(), "{version:?}: {:?}", plan.changes);
        assert_eq!(home.read_settings(), connected, "{version:?}");
        assert_eq!(
            marker(&home).entries,
            set(&planned_events(Some(version))),
            "{version:?}"
        );
    }
}

/// Connect then Disconnect gives back every fixture byte for byte, for every version; and so
/// does an upgrade, a downgrade and an upgrade again before the Disconnect.
#[test]
fn connect_and_disconnect_round_trip_on_every_version() {
    for (name, text) in round_trip_fixtures() {
        for version in [
            None,
            Some(v(2, 1, 20)),
            Some(BEFORE_ELICITATION),
            Some(TERMINAL),
        ] {
            let home = Home::new();
            home.write_settings(&text);
            let integration = Integration::claude_code(&home.paths, version);
            run(&integration, Action::Connect);
            run(&integration, Action::Disconnect);
            assert_eq!(home.read_settings(), text, "{name} {version:?}");
        }

        let home = Home::new();
        home.write_settings(&text);
        run(&home.claude_code_at(TERMINAL), Action::Connect);
        for version in [BEFORE_ELICITATION, v(2, 0, 44), TERMINAL, DESKTOP] {
            let launch = home.claude_code_at(version).repair_on_launch();
            assert_eq!(launch.error, None, "{name} {version:?}");
        }
        let unknown = Integration::claude_code(&home.paths, None);
        run(&unknown, Action::Disconnect);
        assert_eq!(home.read_settings(), text, "{name}: after version changes");
    }
}

/// Without a settings file, the round trip through a downgrade removes the file Nakama created.
#[test]
fn a_created_file_is_removed_after_a_downgrade() {
    let home = Home::new();
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    let launch = home.claude_code_at(v(2, 0, 44)).repair_on_launch();
    assert_eq!(launch.error, None);
    run(&home.claude_code_at(v(2, 0, 44)), Action::Disconnect);
    assert!(!home.settings().exists());
}
