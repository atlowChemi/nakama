//! The version-aware hook plan (INS-8, PRD 05 FR-11a): which hooks a version gets, a downgrade
//! that retires hooks on its own, an upgrade that waits for a reviewed Connect, a version too old
//! or unknown that changes nothing, and Connect and Disconnect giving back the original bytes
//! through all of it.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::targets::claude_hooks::{
    ADDITIONAL_EVENTS, EVENTS, EXEC_FORM_SINCE, Evidence, FIRST_VERSIONS, OLDEST_SUPPORTED,
    first_version, is_nakama_group, planned_events, runs_async, users_part,
};
use super::super::{
    Action, ClaudeCodeVersion, ClaudeHooksTarget, Finding, Integration, MarkerStore, Plan,
    TargetId, TargetMarker, TargetState,
};
use super::{Home, fixture, round_trip_fixtures, run};

const fn v(major: u32, minor: u32, patch: u32) -> ClaudeCodeVersion {
    ClaudeCodeVersion::new(major, minor, patch)
}

/// Desktop's bundled version in HKH-P1b, and the terminal's the same day.
const DESKTOP: ClaudeCodeVersion = v(2, 1, 331);
const TERMINAL: ClaudeCodeVersion = v(2, 1, 332);
/// Supported, but without `PostToolUseFailure` (2.1.119) or exec form (2.1.139).
const OLD: ClaudeCodeVersion = v(2, 1, 110);
/// Has every hook, not exec form yet.
const SHELL_ONLY: ClaudeCodeVersion = v(2, 1, 120);

const HOOKS: TargetId = ClaudeHooksTarget::ID;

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
    let value = settings(home);
    value["hooks"]
        .as_object()
        .map(|events| {
            events
                .keys()
                .filter(|event| nakama_groups(&value, event) == 1)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn marker(home: &Home) -> TargetMarker {
    MarkerStore::new(home.paths.markers_dir())
        .load(HOOKS)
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

fn hooks_findings(integration: &Integration) -> Vec<Finding> {
    integration.verify().targets[1].findings.clone()
}

fn found(finding: fn(TargetId, String) -> Finding, entry: &str) -> Finding {
    finding(HOOKS, entry.to_owned())
}

fn removed(target: TargetId, entry: String) -> Finding {
    Finding::RemovedByUser { target, entry }
}

fn available(target: TargetId, entry: String) -> Finding {
    Finding::Available { target, entry }
}

fn retired(target: TargetId, entry: String) -> Finding {
    Finding::Retired { target, entry }
}

/// Every Nakama handler is in exec form (or not), and `async` exactly where the rule says.
fn every_handler_is_exec(home: &Home, exec: bool) {
    let value = settings(home);
    for (event, groups) in value["hooks"].as_object().unwrap() {
        for group in groups
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| is_nakama_group(g))
        {
            let handler = &group["hooks"][0];
            assert_eq!(handler.get("args").is_some(), exec, "{event}");
            assert_eq!(handler.get("async").is_some(), runs_async(event), "{event}");
        }
    }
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
}

/// The hooks each version gets, in install order. A version unknown or older than Nakama
/// supports gets the conservative set: that of the oldest supported version.
#[test]
fn the_event_set_follows_the_version() {
    let all: Vec<&str> = EVENTS.iter().chain(ADDITIONAL_EVENTS).copied().collect();
    let without_failure: Vec<&str> = all
        .iter()
        .copied()
        .filter(|&e| e != "PostToolUseFailure")
        .collect();
    for (version, want) in [
        (None, &without_failure),
        (Some(v(0, 2, 0)), &without_failure),
        (Some(v(2, 1, 100)), &without_failure),
        (Some(OLDEST_SUPPORTED), &without_failure),
        (Some(OLD), &without_failure),
        (Some(v(2, 1, 119)), &all),
        (Some(DESKTOP), &all),
        (Some(v(3, 0, 0)), &all),
    ] {
        assert_eq!(&planned_events(version), want, "{version:?}");
    }
}

/// Connect installs exactly the version's hooks, in its form, and the review shows only those.
#[test]
fn connect_installs_and_shows_only_the_planned_hooks() {
    for version in [OLD, SHELL_ONLY, EXEC_FORM_SINCE, DESKTOP] {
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
        every_handler_is_exec(&home, version >= EXEC_FORM_SINCE);
        assert_eq!(
            states(&integration),
            [TargetState::Connected, TargetState::Connected],
            "{version:?}"
        );
    }
}

/// Claude Code updates: the launch check adds nothing on its own. The new hook and exec form wait
/// for a Connect the user reviews; the status says so.
#[test]
fn an_upgrade_waits_for_a_reviewed_connect() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    run(&home.claude_code_at(OLD), Action::Connect);
    // The user removes Nakama's SubagentStart entry.
    let mut value = settings(&home);
    value["hooks"]["SubagentStart"]
        .as_array_mut()
        .unwrap()
        .retain(|g| !is_nakama_group(g));
    home.write_settings(&(serde_json::to_string_pretty(&value).unwrap() + "\n"));
    let before = home.read_settings();

    let upgraded = home.claude_code_at(TERMINAL);
    assert_eq!(
        states(&upgraded),
        [TargetState::Connected, TargetState::NeedsRepair]
    );
    assert_eq!(
        hooks_findings(&upgraded),
        [
            found(available, "PostToolUseFailure"),
            found(removed, "SubagentStart"),
            Finding::NewForm { target: HOOKS },
        ]
    );
    let launch = upgraded.repair_on_launch();
    assert_eq!(launch.error, None);
    assert!(launch.repaired.is_empty(), "{:?}", launch.repaired);
    assert_eq!(home.read_settings(), before, "nothing written on its own");

    // The reviewed Connect adds the new hook, restores the removed one and moves to exec form.
    let plan = upgraded.plan(Action::Connect).unwrap();
    assert!(hooks_diff(&plan, &home).contains("\"PostToolUseFailure\""));
    upgraded.apply(&plan).unwrap();
    assert_eq!(installed(&home), set(&planned_events(Some(TERMINAL))));
    every_handler_is_exec(&home, true);
    assert_eq!(
        states(&upgraded),
        [TargetState::Connected, TargetState::Connected]
    );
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
    assert!(hooks_findings(&integration).is_empty());
    let launch = integration.repair_on_launch();
    assert!(launch.repaired.is_empty());
    assert_eq!(home.read_settings(), before);
}

/// A downgrade (or Desktop bundling an older Claude Code than the terminal's) takes out, on its
/// own, the hooks the old version lacks and the exec form it cannot run, and reports it. The
/// user's own hook on the same event stays; the integration stays connected.
#[test]
fn a_downgrade_retires_the_hooks_the_old_version_lacks() {
    let user_failure = r#"{
  "hooks": {
    "PostToolUseFailure": [
      { "hooks": [{ "type": "command", "command": "/usr/local/bin/my-failure-hook" }] }
    ]
  }
}
"#;
    let home = Home::new();
    home.write_settings(user_failure);
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    assert_eq!(nakama_groups(&settings(&home), "PostToolUseFailure"), 1);

    let downgraded = home.claude_code_at(OLD);
    assert_eq!(
        states(&downgraded),
        [TargetState::Connected, TargetState::NeedsRepair]
    );
    let launch = downgraded.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1);
    let planned = set(&planned_events(Some(OLD)));
    assert_eq!(installed(&home), planned);
    every_handler_is_exec(&home, false);
    let recorded = marker(&home);
    assert_eq!(recorded.entries, planned);
    assert_eq!(recorded.retired, set(&["PostToolUseFailure"]));
    let value = settings(&home);
    assert_eq!(nakama_groups(&value, "PostToolUseFailure"), 0);
    assert_eq!(
        value["hooks"]["PostToolUseFailure"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Reported, but nothing to do: still connected.
    assert_eq!(
        launch.health.targets[1].findings,
        [found(retired, "PostToolUseFailure")]
    );
    assert_eq!(
        states(&downgraded),
        [TargetState::Connected, TargetState::Connected]
    );
    // The marker forgot what it recorded under the retired hook.
    let paths: Vec<_> = recorded
        .files
        .values()
        .flat_map(|file| file.edits.paths().cloned().collect::<Vec<_>>())
        .collect();
    assert!(
        paths
            .iter()
            .all(|path| !format!("{path:?}").contains("PostToolUseFailure")),
        "{paths:?}"
    );

    // Disconnect gives back the user's file exactly.
    run(&downgraded, Action::Disconnect);
    assert_eq!(home.read_settings(), user_failure);
}

/// A key Nakama created for a hook it retires goes with it: an unknown event key, even empty,
/// voids the file for a reader before 2.1.101.
#[test]
fn a_retired_hook_leaves_no_empty_key() {
    for start in [
        "{}\n",
        "{\n  \"hooks\": {}\n}\n",
        "{\n  \"hooks\": {\n    \"Stop\": []\n  }\n}\n",
    ] {
        let home = Home::new();
        home.write_settings(start);
        run(&home.claude_code_at(TERMINAL), Action::Connect);
        let launch = home.claude_code_at(OLD).repair_on_launch();
        assert_eq!(launch.error, None);
        assert!(
            settings(&home)["hooks"].get("PostToolUseFailure").is_none(),
            "{start}: {}",
            home.read_settings()
        );
        run(&home.claude_code_at(OLD), Action::Disconnect);
        assert_eq!(home.read_settings(), start);
    }
}

/// A retired hook comes back through the reviewed Connect once every reader has it again.
#[test]
fn a_retired_hook_comes_back_through_connect() {
    let home = Home::new();
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    let launch = home.claude_code_at(OLD).repair_on_launch();
    assert_eq!(launch.error, None);

    let upgraded = home.claude_code_at(TERMINAL);
    assert_eq!(
        hooks_findings(&upgraded),
        [
            found(available, "PostToolUseFailure"),
            Finding::NewForm { target: HOOKS },
        ]
    );
    run(&upgraded, Action::Connect);
    let recorded = marker(&home);
    assert!(recorded.retired.is_empty());
    assert_eq!(recorded.entries, set(&planned_events(Some(TERMINAL))));
    assert_eq!(
        states(&upgraded),
        [TargetState::Connected, TargetState::Connected]
    );
}

/// A hook the user removed and that the old version lacks stays recorded as removed, so after an
/// upgrade it is reported as removed, not offered as new.
#[test]
fn a_hook_the_user_removed_stays_removed_through_a_downgrade() {
    let home = Home::new();
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    let mut value = settings(&home);
    value["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("PostToolUseFailure");
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());

    let launch = home.claude_code_at(OLD).repair_on_launch();
    assert_eq!(launch.error, None);
    assert!(launch.health.targets[1].findings.is_empty());
    assert!(marker(&home).entries.contains("PostToolUseFailure"));
    assert!(marker(&home).retired.is_empty());

    assert_eq!(
        hooks_findings(&home.claude_code_at(TERMINAL)),
        [
            found(removed, "PostToolUseFailure"),
            Finding::NewForm { target: HOOKS },
        ]
    );
}

/// A Claude Code older than Nakama supports counts as an unknown version: nothing installed
/// changes, and the integration stays connected.
#[test]
fn a_version_too_old_changes_nothing() {
    for old in [v(0, 2, 0), v(1, 0, 38), v(2, 1, 100)] {
        let home = Home::new();
        home.write_settings(&fixture("user-hooks.json"));
        run(&home.claude_code_at(TERMINAL), Action::Connect);
        let connected = home.read_settings();
        let integration = home.claude_code_at(old);
        assert_eq!(
            states(&integration),
            [TargetState::Connected, TargetState::Connected],
            "{old:?}"
        );
        let launch = integration.repair_on_launch();
        assert!(launch.repaired.is_empty(), "{old:?}");
        assert_eq!(home.read_settings(), connected, "{old:?}");
        assert_eq!(marker(&home).entries, set(&planned_events(Some(TERMINAL))));
    }
}

/// Connected, but nothing of Nakama's is left in the file: that needs attention, not "connected".
#[test]
fn no_hook_left_needs_attention() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let integration = home.claude_code_at(TERMINAL);
    run(&integration, Action::Connect);
    let mut value = settings(&home);
    for groups in value["hooks"].as_object_mut().unwrap().values_mut() {
        groups
            .as_array_mut()
            .unwrap()
            .retain(|g| !is_nakama_group(g));
    }
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
    assert_eq!(
        states(&integration),
        [TargetState::Connected, TargetState::NeedsRepair]
    );
    let findings = hooks_findings(&integration);
    assert!(
        findings.contains(&Finding::NoHooks { target: HOOKS }),
        "{findings:?}"
    );
}

/// FR-11a: when the version cannot be read, the hooks installed for a known version stay, the
/// additional ones included, and neither Repair nor Connect changes them.
#[test]
fn an_unknown_version_keeps_the_hooks_installed() {
    for version in [OLD, TERMINAL] {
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
    }
}

/// Connect then Disconnect gives back every fixture byte for byte, for every version; and so
/// does a downgrade, an upgrade and a Connect before the Disconnect.
#[test]
fn connect_and_disconnect_round_trip_on_every_version() {
    for (name, text) in round_trip_fixtures() {
        for version in [None, Some(OLD), Some(SHELL_ONLY), Some(TERMINAL)] {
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
        for version in [OLD, TERMINAL, SHELL_ONLY] {
            let launch = home.claude_code_at(version).repair_on_launch();
            assert_eq!(launch.error, None, "{name} {version:?}");
        }
        run(&home.claude_code_at(DESKTOP), Action::Connect);
        let launch = home.claude_code_at(OLD).repair_on_launch();
        assert_eq!(launch.error, None, "{name}");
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
    let launch = home.claude_code_at(OLD).repair_on_launch();
    assert_eq!(launch.error, None);
    run(&home.claude_code_at(OLD), Action::Disconnect);
    assert!(!home.settings().exists());
}

/// The repair guard lets a repair retire Nakama's hooks and the empty keys they leave, and change
/// Nakama's own fields, but nothing else: not a group added, not a user's key removed.
#[test]
fn the_repair_guard_allows_only_retiring_and_owned_fields() {
    let nakama = |event: &str, command: &str| json!({ "hooks": [{ "type": "command", "command": command, "args": [event] }] });
    let guard = "/Users/u/.nakama/bin/nakama-hook";
    let user = json!({ "hooks": [{ "type": "command", "command": "/bin/mine" }] });
    let before = json!({
        "model": "x",
        "hooks": {
            "Stop": [nakama("Stop", "/Users/old/.nakama/bin/nakama-hook")],
            "PostToolUseFailure": [nakama("PostToolUseFailure", guard)],
            "Notification": [user.clone()],
        }
    });
    let plan_retired = set(&["PostToolUseFailure"]);
    let same = |(a, b): (Value, Value)| a == b;
    // Retire one hook (its key goes) and update the other's command: allowed.
    let retired = json!({
        "model": "x",
        "hooks": { "Stop": [nakama("Stop", guard)], "Notification": [user] }
    });
    assert!(same(users_part(
        before.clone(),
        retired.clone(),
        &plan_retired
    )));
    // The same change, with the plan retiring nothing: refused.
    assert!(!same(users_part(
        before.clone(),
        retired.clone(),
        &set(&[])
    )));
    // Nakama's group taken off an event the plan did not retire too: refused.
    let mut stripped = retired.clone();
    stripped["hooks"].as_object_mut().unwrap().remove("Stop");
    assert!(!same(users_part(before.clone(), stripped, &plan_retired)));
    // A user's key removed with it: refused.
    let mut lost = retired;
    lost["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("Notification");
    assert!(!same(users_part(before.clone(), lost, &plan_retired)));
    // A group added: refused.
    let mut added = before.clone();
    added["hooks"]["Elicitation"] = json!([nakama("Elicitation", guard)]);
    assert!(!same(users_part(before.clone(), added, &plan_retired)));
    // An empty key of the user's taken out: refused.
    let mut with_empty = before.clone();
    with_empty["hooks"]["SessionEnd"] = json!([]);
    assert!(!same(users_part(with_empty, before, &plan_retired)));
}

/// The repair guard takes the retired events from the plan's marker, not from the change: a
/// downgrade's own change passes, the same change with Nakama's group also gone from another
/// event (what a planning bug could do) is refused.
#[test]
fn the_repair_guard_checks_the_plans_own_retirements() {
    use super::super::{InstallError, Target};

    let home = Home::new();
    run(&home.claude_code_at(TERMINAL), Action::Connect);
    let downgraded = home.claude_code_at(OLD);
    let plan = downgraded.plan(Action::Repair).unwrap();
    let update = plan.markers.iter().find(|u| u.target == HOOKS).unwrap();
    assert_eq!(
        update
            .new
            .retired
            .difference(&update.old.retired)
            .cloned()
            .collect::<BTreeSet<_>>(),
        set(&["PostToolUseFailure"])
    );
    let mut change = plan
        .changes
        .iter()
        .find(|change| change.path == home.settings())
        .unwrap()
        .clone();
    let target = ClaudeHooksTarget::new(&home.paths, Some(OLD));
    assert_eq!(
        target.check_repair(&change, &update.old, &update.new),
        Ok(())
    );

    let mut after: Value = serde_json::from_str(change.after.as_deref().unwrap()).unwrap();
    assert_eq!(nakama_groups(&after, "Stop"), 1);
    after["hooks"].as_object_mut().unwrap().remove("Stop");
    change.after = Some(serde_json::to_string_pretty(&after).unwrap());
    assert!(matches!(
        target.check_repair(&change, &update.old, &update.new),
        Err(InstallError::Unexpected { .. })
    ));
}

/// An npm install of Claude Code `version` under `prefix` in `home`, as a Node version manager
/// keeps it: `prefix/bin/claude` linked to the package's `cli.js`.
fn npm_install(home: &Home, prefix: &str, version: &str) {
    let prefix = home
        .paths
        .claude_native
        .ancestors()
        .nth(3)
        .unwrap()
        .join(prefix);
    let package = prefix.join("lib/node_modules/@anthropic-ai/claude-code");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("cli.js"), "").unwrap();
    std::fs::write(
        package.join("package.json"),
        format!(r#"{{ "name": "@anthropic-ai/claude-code", "version": "{version}" }}"#),
    )
    .unwrap();
    std::fs::create_dir_all(prefix.join("bin")).unwrap();
    std::os::unix::fs::symlink(package.join("cli.js"), prefix.join("bin/claude")).unwrap();
}

/// Q57, refined in review: nvm's default Node is v18 with Claude Code 2.1.110, the one the user
/// runs, and a v22 nobody uses has 2.1.330. The events follow the newest install, which an older
/// reader ignores, but the form follows the oldest: 2.1.110 has no `args`, so exec form would
/// start the guard with no event and the copy in use would report nothing.
#[test]
fn the_hook_form_follows_the_oldest_install_found() {
    let home = Home::new();
    home.write_settings("{}\n");
    npm_install(&home, ".nvm/versions/node/v18.20.0", "2.1.110");
    npm_install(&home, ".nvm/versions/node/v22.11.0", "2.1.330");
    let versions = super::super::ClaudeCodeVersions::detect(&home.paths, &[]);
    assert_eq!(versions.planned(), Some(v(2, 1, 330)));
    assert_eq!(versions.planned_form(), Some(OLD));

    let integration = Integration::claude_code_for(&home.paths, &versions);
    run(&integration, Action::Connect);
    assert_eq!(installed(&home), set(&planned_events(Some(v(2, 1, 330)))));
    every_handler_is_exec(&home, false);

    // Every install has exec form: exec form.
    let home = Home::new();
    home.write_settings("{}\n");
    npm_install(&home, ".nvm/versions/node/v20.18.0", "2.1.200");
    npm_install(&home, ".nvm/versions/node/v22.11.0", "2.1.330");
    let versions = super::super::ClaudeCodeVersions::detect(&home.paths, &[]);
    assert_eq!(versions.planned_form(), Some(v(2, 1, 200)));
    run(
        &Integration::claude_code_for(&home.paths, &versions),
        Action::Connect,
    );
    every_handler_is_exec(&home, true);

    // Exec form written before the older install appeared is moved back on the launch repair.
    npm_install(&home, ".nvm/versions/node/v18.20.0", "2.1.110");
    let versions = super::super::ClaudeCodeVersions::detect(&home.paths, &[]);
    run(
        &Integration::claude_code_for(&home.paths, &versions),
        Action::Repair,
    );
    every_handler_is_exec(&home, false);
}
