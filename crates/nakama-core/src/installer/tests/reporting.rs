//! Whether sessions report is judged only for a connected integration whose hooks Claude Code
//! would run (INS-9, Q40): blocked hooks and a partial install are reported on their own.

use nakama_schema::Timestamp;
use serde_json::Value;

use super::super::{
    Action, ClaudeCodeVersion, ClaudeKind, ClaudeProcess, Reporting, ReportingInput,
};
use super::{Home, run};

const MINUTE: u64 = 60_000_000;

fn silent_agent() -> [ClaudeProcess; 1] {
    [ClaudeProcess {
        pid: 7,
        kind: ClaudeKind::Desktop,
        version: None,
        started: Some(Timestamp::from_micros(MINUTE)),
        terminal: false,
        from_shell: false,
    }]
}

fn input(processes: &[ClaudeProcess]) -> ReportingInput<'_> {
    ReportingInput {
        now: Timestamp::from_micros(60 * MINUTE),
        since: Timestamp::from_micros(0),
        last_batch: None,
        processes,
    }
}

#[test]
fn only_a_connected_integration_whose_hooks_run_is_judged() {
    let agents = silent_agent();
    let home = Home::new();
    let integration = home.claude_code_at(ClaudeCodeVersion::new(2, 1, 332));
    assert_eq!(
        integration
            .verify()
            .with_reporting(&input(&agents))
            .reporting,
        Reporting::NotChecked,
        "not connected"
    );

    run(&integration, Action::Connect);
    assert!(matches!(
        integration
            .verify()
            .with_reporting(&input(&agents))
            .reporting,
        Reporting::NotReporting { .. }
    ));
    // `verify` alone never judges.
    assert_eq!(integration.verify().reporting, Reporting::NotChecked);

    // The user turns every hook off: that is reported as blocked, not as silence.
    let mut settings: Value = serde_json::from_str(&home.read_settings()).unwrap();
    settings["disableAllHooks"] = Value::Bool(true);
    home.write_settings(&serde_json::to_string_pretty(&settings).unwrap());
    let health = integration.verify().with_reporting(&input(&agents));
    assert!(!health.hooks_blocked.is_empty());
    assert_eq!(health.reporting, Reporting::NotChecked);
}

#[test]
fn permission_prompts_are_reminded_only_with_nakamas_notification_hook() {
    // HKH-9 answers a prompt that got no reminder only when the reminder is installed and runs.
    let home = Home::new();
    let integration = home.claude_code_at(ClaudeCodeVersion::new(2, 1, 332));
    assert!(!integration.verify().reminds_permissions(), "not connected");

    run(&integration, Action::Connect);
    assert!(integration.verify().reminds_permissions());

    // The user removes Nakama's `Notification` hook: prompts are no longer reminded.
    let connected = home.read_settings();
    let mut settings: Value = serde_json::from_str(&connected).unwrap();
    settings["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("Notification");
    home.write_settings(&serde_json::to_string_pretty(&settings).unwrap());
    assert!(!integration.verify().reminds_permissions(), "removed");

    // Another hook removed leaves the reminder.
    let mut settings: Value = serde_json::from_str(&connected).unwrap();
    settings["hooks"].as_object_mut().unwrap().remove("Stop");
    home.write_settings(&serde_json::to_string_pretty(&settings).unwrap());
    assert!(integration.verify().reminds_permissions(), "Stop removed");

    // Every hook turned off: nothing runs, so nothing is reminded.
    let mut settings: Value = serde_json::from_str(&connected).unwrap();
    settings["disableAllHooks"] = Value::Bool(true);
    home.write_settings(&serde_json::to_string_pretty(&settings).unwrap());
    assert!(!integration.verify().reminds_permissions(), "blocked");
}
