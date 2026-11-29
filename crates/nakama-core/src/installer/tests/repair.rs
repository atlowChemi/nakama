//! Verify and repair (PRD 05 FR-6): entries the user removed stay removed, drifted entries and the
//! guard script are brought up to date.

use std::fs;

use serde_json::Value;

use super::super::targets::claude_hooks::{EVENTS, is_nakama_group};
use super::super::{
    Action, ClaudeHooksTarget, Finding, GuardTarget, Integration, Reporting, TargetState,
    guard_script,
};
use super::{Home, fixture, run};

fn states(integration: &Integration) -> Vec<TargetState> {
    let health = integration.verify();
    assert_eq!(health.reporting, Reporting::NotChecked);
    health.targets.into_iter().map(|t| t.state).collect()
}

fn removed(entry: &str) -> Finding {
    Finding::RemovedByUser {
        target: ClaudeHooksTarget::ID,
        entry: entry.to_owned(),
    }
}

#[test]
fn verify_follows_connect_and_disconnect() {
    let home = Home::new();
    home.write_settings(&fixture("real-shape.json"));
    let integration = home.claude_code();
    assert_eq!(
        states(&integration),
        [TargetState::NotConnected, TargetState::NotConnected]
    );
    run(&integration, Action::Connect);
    assert_eq!(
        states(&integration),
        [TargetState::Connected, TargetState::Connected]
    );
    assert!(integration.repair().unwrap().is_empty());
    run(&integration, Action::Disconnect);
    assert_eq!(
        states(&integration),
        [TargetState::NotConnected, TargetState::NotConnected]
    );
}

#[test]
fn an_entry_the_user_removed_is_not_re_added() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let mut value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    for event in ["Stop", "Notification"] {
        value["hooks"][event]
            .as_array_mut()
            .unwrap()
            .retain(|g| !is_nakama_group(g));
    }
    let edited = serde_json::to_string_pretty(&value).unwrap();
    home.write_settings(&edited);

    let health = integration.verify();
    assert_eq!(health.targets[1].state, TargetState::Connected);
    assert_eq!(
        health.targets[1].findings,
        [removed("Notification"), removed("Stop")]
    );

    let plan = integration.repair().unwrap();
    assert!(plan.changes.is_empty());
    assert_eq!(plan.findings, [removed("Notification"), removed("Stop")]);
    assert_eq!(home.read_settings(), edited, "repair wrote nothing");

    // Only Connect adds them back.
    let plan = run(&integration, Action::Connect);
    assert!(plan.findings.is_empty());
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert!(
        value["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .iter()
            .any(is_nakama_group)
    );
    assert!(integration.verify().targets[1].findings.is_empty());
}

#[test]
fn a_deleted_settings_file_is_not_recreated_by_repair() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    fs::remove_file(home.settings()).unwrap();
    let plan = integration.repair().unwrap();
    assert!(plan.changes.is_empty());
    assert_eq!(plan.findings.len(), EVENTS.len());
    assert!(!home.settings().exists());
}

/// The app moved: repair rewrites the guard script for the new helper path, with a backup, and
/// leaves the settings alone (their entries point at the guard, which did not move).
#[test]
fn repair_follows_a_moved_app() {
    let home = Home::new();
    let original = fixture("real-shape.json");
    home.write_settings(&original);
    run(&home.claude_code(), Action::Connect);
    let connected = home.read_settings();
    let old_guard = fs::read_to_string(home.paths.guard()).unwrap();

    let mut paths = home.paths.clone();
    paths.helper = home
        .dir
        .path()
        .join("Applications/Nakama 2.app/Contents/MacOS/nakama");
    let moved = Integration::claude_code(&paths, None);
    assert_eq!(
        states(&moved),
        [TargetState::NeedsRepair, TargetState::Connected]
    );
    let plan = moved.repair().unwrap();
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(plan.changes[0].targets, [GuardTarget::ID]);
    assert_eq!(
        fs::read_to_string(home.paths.guard()).unwrap(),
        guard_script(&paths.helper)
    );
    assert_eq!(
        fs::read_to_string(plan.changes[0].backup.as_ref().unwrap()).unwrap(),
        old_guard
    );
    assert_eq!(home.read_settings(), connected);
    assert_eq!(
        states(&moved),
        [TargetState::Connected, TargetState::Connected]
    );
    run(&moved, Action::Disconnect);
    assert_eq!(home.read_settings(), original);
}

#[test]
fn a_deleted_guard_script_is_put_back() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    fs::remove_file(home.paths.guard()).unwrap();
    assert_eq!(states(&integration)[0], TargetState::NeedsRepair);
    integration.repair().unwrap();
    assert_eq!(
        fs::read_to_string(home.paths.guard()).unwrap(),
        guard_script(&home.paths.helper)
    );
}

/// Entries from an old home are Nakama's by their tag, so repair points them at the guard.
#[test]
fn repair_updates_stale_entries() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let current = home.paths.guard().to_string_lossy().into_owned();
    let stale = home
        .read_settings()
        .replace(&current, "/Users/old/.nakama/bin/nakama-hook");
    home.write_settings(&stale);
    assert_eq!(states(&integration)[1], TargetState::NeedsRepair);
    let plan = integration.repair().unwrap();
    assert_eq!(plan.changes.len(), 1);
    assert!(!home.read_settings().contains("/Users/old/"));
    assert_eq!(states(&integration)[1], TargetState::Connected);
}

#[test]
fn repair_never_installs_what_was_never_connected() {
    let home = Home::new();
    let original = fixture("user-hooks.json");
    home.write_settings(&original);
    let plan = home.claude_code().repair().unwrap();
    assert!(plan.is_empty());
    assert_eq!(home.read_settings(), original);
    assert!(!home.paths.guard().exists());
}
