//! Connect and Disconnect: the preview is the change (AC-2), Connect is idempotent, Disconnect
//! removes exactly what Connect added (AC-1 for the hooks), and the entries' exact shape per hook
//! form and per event (Q34, Q35).

use std::fs;

use serde_json::{Value, json};

use super::super::targets::claude_hooks::{
    EVENTS, EXEC_FORM_SINCE, HookForm, hook_form, is_nakama_group, planned_events, runs_async,
};
use super::super::{
    Action, ChangeKind, ClaudeCodeVersion, ClaudeHooksTarget, Finding, GuardTarget, InstallError,
    Purpose, guard_script,
};
use super::{Home, fixture, fixtures, mode, round_trip_fixtures, run};

/// AC-2: for every fixture, each planned file's text and diff are exactly what is written.
#[test]
fn the_preview_equals_the_applied_change() {
    for (name, text) in fixtures("settings") {
        let home = Home::new();
        home.write_settings(&text);
        let integration = home.claude_code();
        let plan = integration.plan(Action::Connect).unwrap();
        assert_eq!(plan.changes.len(), 2, "{name}");
        integration.apply(&plan).unwrap();
        for change in &plan.changes {
            let written = fs::read_to_string(&change.path).unwrap();
            assert_eq!(change.after.as_deref(), Some(written.as_str()), "{name}");
            let diff = change.diff();
            assert_eq!(diff.new_text(), written, "{name}");
            assert_eq!(
                diff.old_text(),
                change.before.clone().unwrap_or_default(),
                "{name}"
            );
            assert_eq!(mode(&change.path), change.mode, "{name}");
        }
    }
}

#[test]
fn the_plan_lists_the_guard_script_then_the_hooks() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let plan = home.claude_code().plan(Action::Connect).unwrap();
    let files: Vec<_> = plan
        .changes
        .iter()
        .map(|c| {
            (
                c.targets.clone(),
                c.purposes.clone(),
                c.kind,
                c.backup.is_some(),
            )
        })
        .collect();
    assert_eq!(
        files,
        [
            (
                vec![GuardTarget::ID],
                vec![Purpose::GuardScript],
                ChangeKind::Create,
                false
            ),
            (
                vec![ClaudeHooksTarget::ID],
                vec![Purpose::Hooks],
                ChangeKind::Modify,
                true
            ),
        ]
    );
    let hooks = &plan.changes[1];
    assert_eq!(
        hooks.backup.as_deref(),
        Some(
            home.paths
                .claude_config_dir
                .join("settings.json.nakama-backup")
                .as_path()
        )
    );
    let guard = plan.changes[0].diff();
    assert_eq!(
        (guard.added, guard.removed),
        (guard_script(&home.paths.helper).lines().count(), 0)
    );
    let (added, removed) = plan.totals();
    assert_eq!(removed, 0);
    assert_eq!(added, guard.added + hooks.diff().added);
    // Nothing is written until the plan is applied.
    assert!(!home.paths.guard().exists());
    assert_eq!(home.read_settings(), fixture("user-hooks.json"));
}

#[test]
fn connect_twice_changes_nothing() {
    for (name, text) in fixtures("settings") {
        let home = Home::new();
        home.write_settings(&text);
        let integration = home.claude_code();
        run(&integration, Action::Connect);
        let connected = home.read_settings();
        let marker = fs::read(integration.markers.path(ClaudeHooksTarget::ID)).unwrap();
        let again = integration.plan(Action::Connect).unwrap();
        assert!(again.is_empty(), "{name}: {:?}", again.changes);
        integration.apply(&again).unwrap();
        assert_eq!(home.read_settings(), connected, "{name}");
        assert_eq!(
            fs::read(integration.markers.path(ClaudeHooksTarget::ID)).unwrap(),
            marker
        );
    }
}

/// AC-1 for the hooks target, through files: Disconnect removes exactly the added entries, the
/// guard script and the markers.
#[test]
fn disconnect_removes_exactly_the_added_entries() {
    for (name, text) in round_trip_fixtures() {
        for version in [None, Some(ClaudeCodeVersion::new(2, 1, 100))] {
            let home = Home::new();
            home.write_settings(&text);
            let integration = super::super::Integration::claude_code(&home.paths, version);
            run(&integration, Action::Connect);
            assert_ne!(home.read_settings(), text, "{name}");
            let plan = run(&integration, Action::Disconnect);
            assert_eq!(
                plan.changes.iter().map(|c| c.kind).collect::<Vec<_>>(),
                [ChangeKind::Modify, ChangeKind::Delete],
                "{name}: hooks first, then the guard script"
            );
            assert_eq!(home.read_settings(), text, "{name} {version:?}");
            assert!(!home.paths.guard().exists(), "{name}");
            assert!(
                !home
                    .paths
                    .markers_dir()
                    .join("claude-code-hooks.json")
                    .exists()
            );
            assert!(!home.paths.markers_dir().join("nakama-hook.json").exists());
            assert!(integration.plan(Action::Disconnect).unwrap().is_empty());
        }
    }
}

#[test]
fn disconnect_keeps_hooks_the_user_added_after_connect() {
    let home = Home::new();
    let original = fixture("real-shape.json");
    home.write_settings(&original);
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let mut value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let user_group = json!({"hooks": [{"type": "command", "command": "afplay done.aiff"}]});
    value["hooks"]["Stop"]
        .as_array_mut()
        .unwrap()
        .push(user_group.clone());
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
    run(&integration, Action::Disconnect);
    let after: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(after["hooks"]["Stop"], json!([user_group]));
    let mut expected: Value = serde_json::from_str(&original).unwrap();
    expected["hooks"]["Stop"] = json!([user_group]);
    assert_eq!(after, expected);
}

#[test]
fn a_missing_settings_file_is_created_and_removed_again() {
    let home = Home::new();
    let integration = home.claude_code();
    let plan = run(&integration, Action::Connect);
    assert_eq!(plan.changes[1].kind, ChangeKind::Create);
    assert_eq!(plan.changes[1].backup, None);
    assert_eq!(mode(&home.settings()), 0o644);
    let connected: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(
        connected["hooks"].as_object().unwrap().len(),
        planned_events(None).len()
    );
    let plan = run(&integration, Action::Disconnect);
    assert_eq!(plan.changes[0].kind, ChangeKind::Delete);
    assert!(!home.settings().exists());
    // The deleted file was backed up first.
    assert_eq!(
        fs::read_to_string(
            home.paths
                .claude_config_dir
                .join("settings.json.nakama-backup")
        )
        .unwrap(),
        plan.changes[0].before.clone().unwrap()
    );
}

#[test]
fn a_created_settings_file_the_user_added_to_stays() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let mut value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    value["model"] = json!("opus");
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
    run(&integration, Action::Disconnect);
    let after: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(after, json!({"model": "opus"}));
}

fn handler(home: &Home, event: &str) -> Value {
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let group = value["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| is_nakama_group(g))
        .unwrap_or_else(|| panic!("no Nakama group for {event}"))
        .clone();
    assert_eq!(
        group.as_object().unwrap().len(),
        1,
        "only `hooks` in the group"
    );
    let handlers = group["hooks"].as_array().unwrap();
    assert_eq!(handlers.len(), 1);
    handlers[0].clone()
}

/// Tool hooks have no `matcher`, so they fire for every tool, MCP tools included: the helper
/// reads Claude Desktop's `mcp__ccd_session__start_session` from `PostToolUse` to link the session
/// it starts (PRD 04 FR-9a).
#[test]
fn tool_hooks_match_every_tool() {
    for version in [None, Some(ClaudeCodeVersion::new(2, 1, 322))] {
        let home = Home::new();
        home.write_settings("{}\n");
        let integration = match version {
            Some(version) => home.claude_code_at(version),
            None => home.claude_code(),
        };
        run(&integration, Action::Connect);
        let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
        for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
            // `PostToolUseFailure` is not in the set for an unknown version.
            for group in value["hooks"][event].as_array().into_iter().flatten() {
                assert!(group.get("matcher").is_none(), "{event}: {group}");
            }
        }
    }
}

/// Q35: exec form from 2.1.139 and for an unknown version, a shell command line before it.
#[test]
fn the_hook_form_follows_the_version() {
    assert_eq!(hook_form(None), HookForm::Shell);
    assert_eq!(hook_form(Some(EXEC_FORM_SINCE)), HookForm::Exec);
    assert_eq!(
        hook_form(Some(ClaudeCodeVersion::new(2, 1, 322))),
        HookForm::Exec
    );
    assert_eq!(
        hook_form(Some(ClaudeCodeVersion::new(3, 0, 0))),
        HookForm::Exec
    );
    assert_eq!(
        hook_form(Some(ClaudeCodeVersion::new(2, 1, 138))),
        HookForm::Shell
    );
    assert_eq!(
        hook_form(Some(ClaudeCodeVersion::new(1, 9, 999))),
        HookForm::Shell
    );

    assert_eq!(
        ClaudeCodeVersion::parse("2.1.322 (Claude Code)\n"),
        Some(ClaudeCodeVersion::new(2, 1, 322))
    );
    for bad in ["", "Claude Code", "2.1", "2.1.x", "2.1.3.4"] {
        assert_eq!(ClaudeCodeVersion::parse(bad), None, "{bad}");
    }
}

#[test]
fn exec_form_entries_are_written_exactly() {
    let home = Home::new();
    home.write_settings("{}\n");
    run(
        &home.claude_code_at(ClaudeCodeVersion::new(2, 1, 322)),
        Action::Connect,
    );
    let guard = home.paths.guard().to_string_lossy().into_owned();
    assert_eq!(
        handler(&home, "Stop"),
        json!({"type": "command", "command": guard, "args": ["Stop"]})
    );
    assert_eq!(
        handler(&home, "SessionStart"),
        json!({"type": "command", "command": guard, "args": ["SessionStart"], "async": true})
    );
    // RPL-1: Claude Code lets the permission hold run for a day, not its default 600 s.
    assert_eq!(
        handler(&home, "PermissionRequest"),
        json!({"type": "command", "command": guard, "args": ["PermissionRequest"], "timeout": 86_400})
    );
    // Key order as written: type, command, args, async.
    let text = home.read_settings();
    let line = text.lines().find(|l| l.contains("\"PreToolUse\"")).unwrap();
    assert!(line.ends_with('['), "{line}");
    assert!(text.contains(&format!(
        "\"type\": \"command\",\n            \"command\": \"{guard}\",\n            \"args\": [\n              \"PreToolUse\"\n            ],\n            \"async\": true"
    )));
}

#[test]
fn shell_form_entries_are_written_exactly() {
    let home = Home::new();
    home.write_settings("{}\n");
    run(
        &home.claude_code_at(ClaudeCodeVersion::new(2, 1, 100)),
        Action::Connect,
    );
    let guard = home.paths.guard().to_string_lossy().into_owned();
    assert_eq!(
        handler(&home, "PermissionRequest"),
        json!({"type": "command", "command": format!("'{guard}' PermissionRequest"), "timeout": 86_400})
    );
    assert_eq!(
        handler(&home, "UserPromptSubmit"),
        json!({"type": "command", "command": format!("'{guard}' UserPromptSubmit"), "async": true})
    );
}

/// Q34: `Stop`, `StopFailure`, `SessionEnd` and the decision hook `PermissionRequest` are sync;
/// every other hook is async.
#[test]
fn sync_and_async_per_event() {
    let home = Home::new();
    run(
        &home.claude_code_at(ClaudeCodeVersion::new(2, 1, 322)),
        Action::Connect,
    );
    let sync = ["PermissionRequest", "Stop", "StopFailure", "SessionEnd"];
    for &event in EVENTS {
        let handler = handler(&home, event);
        let expected = !sync.contains(&event);
        assert_eq!(runs_async(event), expected, "{event}");
        // Listed in the shared rule (Q33): a hook missing from it would be installed sync.
        let listed = if expected {
            nakama_schema::hooks::ASYNC_HOOKS
        } else {
            nakama_schema::hooks::WAITED_HOOKS
        };
        assert!(listed.contains(&event), "{event}");
        assert_eq!(
            handler.get("async").and_then(Value::as_bool),
            expected.then_some(true),
            "{event}"
        );
    }
    assert_eq!(
        EVENTS,
        [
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
        ],
        "every hook in PRD 04's table"
    );
}

/// Connect after a Claude Code upgrade switches the entries to exec form in place. A repair does
/// not: the user reviews the change (INS-8).
#[test]
fn a_new_hook_form_replaces_the_entries_in_place() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    run(
        &home.claude_code_at(ClaudeCodeVersion::new(2, 1, 120)),
        Action::Connect,
    );
    let shell = home.read_settings();
    let upgraded = home.claude_code_at(ClaudeCodeVersion::new(2, 1, 322));
    assert!(upgraded.repair().unwrap().changes.is_empty());
    assert_eq!(home.read_settings(), shell);
    let plan = run(&upgraded, Action::Connect);
    let diff = plan
        .changes
        .iter()
        .find(|change| change.path == home.settings())
        .unwrap()
        .diff();
    assert!(diff.removed >= EVENTS.len(), "a command line per event");
    assert_ne!(home.read_settings(), shell);
    assert_eq!(handler(&home, "Stop")["args"], json!(["Stop"]));
    let guard = home.paths.guard().to_string_lossy().into_owned();
    assert_eq!(handler(&home, "Stop")["command"], json!(guard));
    run(&home.claude_code(), Action::Disconnect);
    assert_eq!(home.read_settings(), fixture("user-hooks.json"));
}

#[test]
fn a_stale_nakama_entry_is_replaced_and_then_removed() {
    let home = Home::new();
    home.write_settings(&fixture("stale-nakama-path.json"));
    run(&home.claude_code(), Action::Connect);
    let guard = home.paths.guard().to_string_lossy().into_owned();
    // The stale entry is a shell command line; with the version unknown it keeps that form.
    assert_eq!(
        handler(&home, "Stop")["command"],
        json!(format!("'{guard}' Stop"))
    );
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(
        value["hooks"]["Stop"].as_array().unwrap().len(),
        1,
        "replaced, not added"
    );
    run(&home.claude_code(), Action::Disconnect);
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(value["hooks"]["Stop"], json!([]));
}

#[test]
fn a_nakama_handler_in_a_user_group_is_left_there() {
    let home = Home::new();
    let original = fixture("mixed-group.json");
    home.write_settings(&original);
    let plan = run(&home.claude_code(), Action::Connect);
    assert!(plan.findings.contains(&Finding::InUserGroup {
        target: ClaudeHooksTarget::ID,
        entry: "Stop".to_owned(),
    }));
    let before: Value = serde_json::from_str(&original).unwrap();
    let after: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(after["hooks"]["Stop"], before["hooks"]["Stop"]);
    run(&home.claude_code(), Action::Disconnect);
    let after: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let handlers = after["hooks"]["Stop"][0]["hooks"].as_array().unwrap();
    assert!(
        handlers
            .iter()
            .all(|h| !h["command"].as_str().unwrap().contains("nakama-hook"))
    );
    assert_eq!(
        handlers.len(),
        before["hooks"]["Stop"][0]["hooks"]
            .as_array()
            .unwrap()
            .len()
            - 1
    );
}

/// Q37: a file with comments or trailing commas is refused with a typed error, and nothing is
/// written.
#[test]
fn settings_that_are_not_strict_json_are_refused() {
    for text in [
        "{\n  // mine\n  \"model\": \"opus\"\n}\n",
        "{\"model\": \"opus\",}",
    ] {
        let home = Home::new();
        home.write_settings(text);
        let error = home.claude_code().plan(Action::Connect).unwrap_err();
        assert!(
            matches!(error, InstallError::NotStrictJson { .. }),
            "{error:?}"
        );
        assert_eq!(error.path(), home.settings());
        assert!(error.to_string().contains("not plain JSON"), "{error}");
    }
    let home = Home::new();
    home.write_settings("{\"model\": ");
    let error = home.claude_code().plan(Action::Connect).unwrap_err();
    assert!(
        matches!(error, InstallError::InvalidJson { .. }),
        "{error:?}"
    );
    home.write_settings("{\"hooks\": []}");
    let error = home.claude_code().plan(Action::Connect).unwrap_err();
    assert!(
        matches!(error, InstallError::UnexpectedShape { .. }),
        "{error:?}"
    );
    assert!(!home.paths.guard().exists());
}

#[test]
fn a_symlinked_settings_file_is_written_through_the_link() {
    let home = Home::new();
    let dotfiles = home.dir.path().join("dotfiles");
    fs::create_dir(&dotfiles).unwrap();
    let real = dotfiles.join("settings.json");
    let original = fixture("four-spaces.json");
    fs::write(&real, &original).unwrap();
    std::os::unix::fs::symlink(&real, home.settings()).unwrap();
    run(&home.claude_code(), Action::Connect);
    assert!(
        fs::symlink_metadata(home.settings())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_ne!(fs::read_to_string(&real).unwrap(), original);
    run(&home.claude_code(), Action::Disconnect);
    assert!(
        fs::symlink_metadata(home.settings())
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&real).unwrap(), original);

    fs::remove_file(&real).unwrap();
    let error = home.claude_code().plan(Action::Connect).unwrap_err();
    assert!(
        matches!(error, InstallError::DanglingSymlink { .. }),
        "{error:?}"
    );

    fs::remove_file(home.settings()).unwrap();
    fs::create_dir(home.settings()).unwrap();
    let error = home.claude_code().plan(Action::Connect).unwrap_err();
    assert!(matches!(error, InstallError::NotAFile { .. }), "{error:?}");
}

#[test]
fn detect_looks_for_the_config_directory() {
    let home = Home::new();
    assert!(home.claude_code().detect().installed);
    fs::remove_dir(&home.paths.claude_config_dir).unwrap();
    assert!(!home.claude_code().detect().installed);
}
