//! The probe's extra hooks (HKH-P1b): a development build started with
//! `NAKAMA_PROBE_EXTRA_HOOKS=1` also installs [`PROBE_EXTRA_EVENTS`]. Connect with the switch adds
//! them as Nakama's; Repair and the launch check leave them alone either way; Disconnect, and a
//! Connect without the switch, remove them and nothing of the user's.

use serde_json::Value;

use super::super::targets::claude_hooks::{
    PROBE_EXTRA_EVENTS, is_nakama_group, planned_events, runs_async,
};
use super::super::{Action, ClaudeHooksTarget, TargetState};
use super::{Home, fixture, run};

/// A user's own `PreCompact` hook, which nothing of Nakama's may touch.
const USER_PRE_COMPACT: &str = r#"{
  "hooks": {
    "PreCompact": [
      { "hooks": [{ "type": "command", "command": "/usr/local/bin/my-pre-compact" }] }
    ]
  }
}
"#;

fn settings(home: &Home) -> Value {
    serde_json::from_str(&home.read_settings()).unwrap()
}

fn nakama_groups(value: &Value, event: &str) -> usize {
    value["hooks"][event].as_array().map_or(0, |groups| {
        groups.iter().filter(|g| is_nakama_group(g)).count()
    })
}

fn hooks_settings_diff(plan: &super::super::Plan, home: &Home) -> String {
    plan.changes
        .iter()
        .find(|change| change.path == home.settings())
        .map(|change| change.diff().new_text())
        .unwrap_or_default()
}

fn assert_connected_without_findings(home: &Home, integration: &super::super::Integration) {
    let health = integration.verify();
    for target in &health.targets {
        assert_eq!(target.state, TargetState::Connected, "{:?}", target.target);
        assert!(target.findings.is_empty(), "{:?}", target.findings);
    }
    let before = home.read_settings();
    let launch = integration.repair_on_launch();
    assert!(launch.repaired.is_empty(), "{:?}", launch.repaired);
    assert!(launch.error.is_none(), "{:?}", launch.error);
    assert_eq!(home.read_settings(), before);
}

#[test]
fn the_switch_adds_the_extra_hooks_sync_and_only_with_it() {
    let without = Home::new();
    let plan = without.claude_code().plan(Action::Connect).unwrap();
    let text = hooks_settings_diff(&plan, &without);
    for event in PROBE_EXTRA_EVENTS {
        assert!(!text.contains(event), "{event} without the switch");
    }

    let home = Home::new();
    let integration = home.claude_code_probe();
    let plan = run(&integration, Action::Connect);
    let text = hooks_settings_diff(&plan, &home);
    let value = settings(&home);
    for &event in planned_events(None).iter().chain(PROBE_EXTRA_EVENTS) {
        assert!(text.contains(event), "{event} is in the reviewed diff");
        assert_eq!(nakama_groups(&value, event), 1, "{event}");
    }
    for &event in PROBE_EXTRA_EVENTS {
        // Unknown to the shared async rule, so installed sync, the safe default.
        assert!(!runs_async(event), "{event}");
        let group = value["hooks"][event]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| is_nakama_group(g))
            .unwrap();
        assert_eq!(group["hooks"][0].get("async"), None, "{event}");
    }
    let marker = plan
        .markers
        .iter()
        .find(|m| m.target == ClaudeHooksTarget::ID)
        .unwrap();
    for event in PROBE_EXTRA_EVENTS {
        assert!(
            marker.new.entries.contains(*event),
            "{event} is recorded as Nakama's"
        );
    }
    // Connecting again with the switch changes nothing.
    assert!(
        integration
            .plan(Action::Connect)
            .unwrap()
            .changes
            .is_empty()
    );
}

#[test]
fn repair_and_the_launch_check_leave_them_alone_either_way() {
    // Installed with the switch, checked without it: not drift.
    let home = Home::new();
    run(&home.claude_code_probe(), Action::Connect);
    assert_connected_without_findings(&home, &home.claude_code());
    for event in PROBE_EXTRA_EVENTS {
        assert_eq!(nakama_groups(&settings(&home), event), 1, "{event} stays");
    }

    // Installed without it, checked with it: not re-added, not reported as removed.
    let home = Home::new();
    run(&home.claude_code(), Action::Connect);
    assert_connected_without_findings(&home, &home.claude_code_probe());
    for event in PROBE_EXTRA_EVENTS {
        assert_eq!(
            nakama_groups(&settings(&home), event),
            0,
            "{event} not added"
        );
    }
}

#[test]
fn a_connect_without_the_switch_removes_them_and_keeps_the_users_hooks() {
    // The same result as never having had them.
    let expected = Home::new();
    expected.write_settings(USER_PRE_COMPACT);
    run(&expected.claude_code(), Action::Connect);

    let home = Home::new();
    home.write_settings(USER_PRE_COMPACT);
    run(&home.claude_code_probe(), Action::Connect);
    assert_eq!(nakama_groups(&settings(&home), "PreCompact"), 1);
    let plan = run(&home.claude_code(), Action::Connect);
    let normalized = |home: &Home| {
        let root = home.dir.path().to_string_lossy().into_owned();
        home.read_settings().replace(&root, "<home>")
    };
    assert_eq!(normalized(&home), normalized(&expected));
    let marker = plan
        .markers
        .iter()
        .find(|m| m.target == ClaudeHooksTarget::ID)
        .unwrap();
    for event in PROBE_EXTRA_EVENTS {
        assert!(
            !marker.new.entries.contains(*event),
            "{event} no longer recorded"
        );
    }
    let value = settings(&home);
    assert_eq!(value["hooks"]["PreCompact"].as_array().unwrap().len(), 1);
    assert_eq!(nakama_groups(&value, "PreCompact"), 0);
    for event in PROBE_EXTRA_EVENTS.iter().filter(|&&e| e != "PreCompact") {
        assert!(
            value["hooks"].get(*event).is_none(),
            "{event}'s array is gone"
        );
    }
}

#[test]
fn disconnect_without_the_switch_removes_them() {
    for original in [fixture("real-shape.json"), USER_PRE_COMPACT.to_owned()] {
        let home = Home::new();
        home.write_settings(&original);
        run(&home.claude_code_probe(), Action::Connect);
        run(&home.claude_code(), Action::Disconnect);
        assert_eq!(home.read_settings(), original);
    }
    // A file Nakama created goes away again.
    let home = Home::new();
    run(&home.claude_code_probe(), Action::Connect);
    run(&home.claude_code(), Action::Disconnect);
    assert!(!home.settings().exists());
}

/// The hooks target's file marker for `settings.json` after `plan`.
fn file_marker(plan: &super::super::Plan, home: &Home) -> super::super::marker::FileMarker {
    plan.markers
        .iter()
        .find(|m| m.target == ClaudeHooksTarget::ID)
        .unwrap()
        .new
        .files
        .get(&home.settings())
        .cloned()
        .unwrap_or_default()
}

/// A Connect that drops the extra hooks also forgets what it had recorded about them: the marker
/// is the one a plain Connect alone leaves.
#[test]
fn a_connect_without_the_switch_forgets_their_records() {
    for original in [
        None,
        Some(fixture("real-shape.json")),
        Some(USER_PRE_COMPACT.to_owned()),
    ] {
        let expected = Home::new();
        let home = Home::new();
        if let Some(text) = &original {
            expected.write_settings(text);
            home.write_settings(text);
        }
        let alone = run(&expected.claude_code(), Action::Connect);
        run(&home.claude_code_probe(), Action::Connect);
        let after = run(&home.claude_code(), Action::Connect);
        assert_eq!(
            file_marker(&after, &home),
            file_marker(&alone, &expected),
            "{original:?}"
        );
    }
}

/// A key the user writes for an event Nakama no longer installs is the user's: a later Connect
/// with the switch and a Disconnect leave it.
#[test]
fn a_users_key_on_a_dropped_event_survives_disconnect() {
    let home = Home::new();
    run(&home.claude_code_probe(), Action::Connect);
    run(&home.claude_code(), Action::Connect);
    let mut value = settings(&home);
    value["hooks"]["PreCompact"] = Value::Array(Vec::new());
    home.write_settings(&format!(
        "{}\n",
        serde_json::to_string_pretty(&value).unwrap()
    ));
    run(&home.claude_code_probe(), Action::Connect);
    assert_eq!(nakama_groups(&settings(&home), "PreCompact"), 1);
    run(&home.claude_code(), Action::Disconnect);
    let value = settings(&home);
    assert_eq!(
        value["hooks"]["PreCompact"],
        Value::Array(Vec::new()),
        "the user's key stays"
    );
    for event in PROBE_EXTRA_EVENTS.iter().filter(|&&e| e != "PreCompact") {
        assert!(value["hooks"].get(*event).is_none(), "{event}");
    }
}
