//! Verify and repair (PRD 05 FR-6): entries the user removed stay removed, drifted entries and the
//! guard script are brought up to date.

use std::fs;

use serde_json::Value;

use super::super::targets::claude_hooks::{is_nakama_group, planned_events};
use super::super::{
    Action, ClaudeHooksTarget, Finding, GuardTarget, InstallError, Integration, Repair, RepairLog,
    Reporting, TargetState, guard_script,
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
    // Every entry is reported removed, and nothing of Nakama's is left.
    assert_eq!(plan.findings.len(), planned_events(None).len() + 1);
    assert_eq!(
        plan.findings.last(),
        Some(&Finding::NoHooks {
            target: ClaudeHooksTarget::ID
        })
    );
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

/// What a file is now, or `None`.
fn read(path: &std::path::Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

/// AC-4: the app moved and the home's entries point at an old guard path. The launch check
/// rewrites the guard script for the new helper and the entries for the new guard, with backups,
/// records both repairs, and leaves every other byte as it was.
#[test]
fn the_launch_check_follows_a_moved_app_and_changes_nothing_else() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    run(&home.claude_code(), Action::Connect);
    let guard = home.paths.guard().to_string_lossy().into_owned();
    let old_guard = "/Users/old/.nakama/bin/nakama-hook";
    let stale = home.read_settings().replace(&guard, old_guard);
    home.write_settings(&stale);

    let mut paths = home.paths.clone();
    paths.helper = home
        .dir
        .path()
        .join("Applications/Moved.app/Contents/MacOS/nakama");
    let moved = Integration::claude_code(&paths, None);
    let launch = moved.repair_on_launch();

    assert_eq!(launch.error, None);
    assert_eq!(
        launch
            .health
            .targets
            .iter()
            .map(|t| &t.state)
            .collect::<Vec<_>>(),
        [&TargetState::Connected, &TargetState::Connected]
    );
    let after = home.read_settings();
    assert_eq!(
        after.replace(&guard, old_guard),
        stale,
        "only the guard path changed"
    );
    assert_eq!(
        fs::read_to_string(home.paths.guard()).unwrap(),
        guard_script(&paths.helper)
    );
    let settings_backup = crate::installer::files::backup_path(&home.settings());
    assert_eq!(fs::read_to_string(settings_backup).unwrap(), stale);

    let recorded = moved.repairs().unwrap();
    assert_eq!(recorded, launch.repaired);
    let targets: Vec<&[String]> = recorded.iter().map(|r| r.targets.as_slice()).collect();
    assert_eq!(targets, [["nakama-hook"], ["claude-code-hooks"]]);
    assert!(recorded.iter().all(|r| r.backup.is_some()));

    // The next launch finds nothing to do and records nothing more.
    let again = moved.repair_on_launch();
    assert!(again.repaired.is_empty());
    assert_eq!(moved.repairs().unwrap().len(), 2);
}

/// A launch with everything current, or nothing connected, writes nothing at all.
#[test]
fn the_launch_check_writes_nothing_when_nothing_needs_it() {
    let home = Home::new();
    let original = fixture("user-hooks.json");
    home.write_settings(&original);
    let integration = home.claude_code();
    let launch = integration.repair_on_launch();
    assert!(launch.repaired.is_empty());
    assert_eq!(launch.error, None);
    assert_eq!(home.read_settings(), original);
    assert!(
        !home.paths.support_dir.exists(),
        "no marker or repairs list"
    );

    run(&integration, Action::Connect);
    let connected = home.read_settings();
    assert!(integration.repair_on_launch().repaired.is_empty());
    assert_eq!(home.read_settings(), connected);
    assert!(integration.repairs().unwrap().is_empty());
}

/// An entry the user removed is reported, not re-added, by the launch check, even when another
/// entry needs a repair in the same file.
#[test]
fn the_launch_check_reports_removed_entries_and_leaves_them_out() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let mut value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    value["hooks"]["Stop"]
        .as_array_mut()
        .unwrap()
        .retain(|g| !is_nakama_group(g));
    let guard = home.paths.guard().to_string_lossy().into_owned();
    let edited = serde_json::to_string_pretty(&value)
        .unwrap()
        .replace(&guard, "/Users/old/.nakama/bin/nakama-hook");
    home.write_settings(&edited);

    let launch = integration.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1);
    assert_eq!(launch.health.targets[1].findings, [removed("Stop")]);
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert!(
        !value["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .iter()
            .any(is_nakama_group),
        "Stop was not re-added"
    );
    assert!(!home.read_settings().contains("/Users/old/"));
}

/// Repair restores only the fields Nakama owns on its handlers: a `timeout` and a `matcher` the
/// user added stay, a stale command and a changed `async` are put back.
#[test]
fn repair_restores_only_owned_fields() {
    let home = Home::new();
    home.write_settings("{}\n");
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let mut value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let group = &mut value["hooks"]["PreToolUse"][0];
    group["matcher"] = Value::from("Bash");
    let handler = &mut group["hooks"][0];
    handler["timeout"] = Value::from(5);
    handler["async"] = Value::from(false);
    let guard = home.paths.guard().to_string_lossy().into_owned();
    let command = handler["command"]
        .as_str()
        .unwrap()
        .replace(&guard, "/Users/old/.nakama/bin/nakama-hook");
    handler["command"] = Value::from(command);
    home.write_settings(&serde_json::to_string_pretty(&value).unwrap());

    let launch = integration.repair_on_launch();
    assert_eq!(launch.error, None);
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    let group = &value["hooks"]["PreToolUse"][0];
    assert_eq!(group["matcher"], "Bash");
    assert_eq!(group["hooks"][0]["timeout"], 5);
    assert_eq!(group["hooks"][0]["async"], true);
    assert!(
        group["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains(&guard)
    );
}

/// RPL-1: `PermissionRequest`'s `timeout` is Nakama's. An entry from before the hold gets it from
/// the launch check, a changed one is put back, and Disconnect leaves nothing of it.
#[test]
fn repair_gives_the_permission_entry_its_hold_timeout() {
    let home = Home::new();
    home.write_settings("{}\n");
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let hold = Value::from(nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS);
    let timeout =
        |value: &Value| value["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"].clone();
    let connected: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(timeout(&connected), hold);

    for before in [None, Some(Value::from(5))] {
        let mut value = connected.clone();
        let handler = value["hooks"]["PermissionRequest"][0]["hooks"][0]
            .as_object_mut()
            .unwrap();
        match &before {
            None => handler.remove("timeout"),
            Some(changed) => handler.insert("timeout".to_owned(), changed.clone()),
        };
        home.write_settings(&serde_json::to_string_pretty(&value).unwrap());
        let launch = integration.repair_on_launch();
        assert_eq!(launch.error, None, "{before:?}");
        assert_eq!(launch.repaired.len(), 1, "{before:?}");
        let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
        assert_eq!(timeout(&value), hold, "{before:?}");
        // Another hook's `timeout` is still the user's.
        assert_eq!(value["hooks"]["Stop"][0]["hooks"][0].get("timeout"), None);
    }

    run(&integration, Action::Disconnect);
    let value: Value = serde_json::from_str(&home.read_settings()).unwrap();
    assert_eq!(value, serde_json::json!({}));
}

/// The guard script was replaced by a script of the user's own: it is not Nakama's any more, so
/// the launch check writes nothing (not even a backup) and says why.
#[test]
fn the_launch_check_never_overwrites_a_guard_the_user_replaced() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let own = "#!/bin/sh\necho mine\n";
    fs::write(home.paths.guard(), own).unwrap();
    let backup = crate::installer::files::backup_path(&home.paths.guard());
    let settings = read(&home.settings());

    let launch = integration.repair_on_launch();
    assert!(
        matches!(launch.error, Some(InstallError::Unexpected { .. })),
        "{launch:?}"
    );
    assert!(launch.repaired.is_empty());
    assert_eq!(fs::read_to_string(home.paths.guard()).unwrap(), own);
    assert!(!backup.exists());
    assert_eq!(read(&home.settings()), settings);
    assert!(integration.repairs().unwrap().is_empty());
}

/// `settings.json` became something Nakama cannot edit (not strict JSON, or cut short): the launch
/// check writes nothing, the guard it would also repair included, and reports the error.
#[test]
fn the_launch_check_never_writes_a_file_it_does_not_expect() {
    for rewritten in [
        "{\n  // a comment\n  \"hooks\": {}\n}\n",
        "{\"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"comm",
    ] {
        let home = Home::new();
        let integration = home.claude_code();
        run(&integration, Action::Connect);
        // The guard is stale too, so the check would repair something.
        fs::remove_file(home.paths.guard()).unwrap();
        home.write_settings(rewritten);

        let launch = integration.repair_on_launch();
        assert!(launch.error.is_some(), "{rewritten}");
        assert_eq!(home.read_settings(), rewritten);
        assert!(!home.paths.guard().exists(), "a plan is all or nothing");
        assert!(!crate::installer::files::backup_path(&home.settings()).exists());
    }
}

/// The hooks target refuses a repair whose change reaches past Nakama's own fields, whatever
/// produced it.
#[test]
fn the_hooks_target_refuses_a_change_to_the_users_settings() {
    use super::super::Target;

    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let guard = home.paths.guard().to_string_lossy().into_owned();
    home.write_settings(
        &home
            .read_settings()
            .replace(&guard, "/Users/old/.nakama/bin/nakama-hook"),
    );
    let plan = integration.plan(Action::Repair).unwrap();
    let mut change = plan.changes[0].clone();
    let update = plan
        .markers
        .iter()
        .find(|update| update.target == ClaudeHooksTarget::ID)
        .unwrap();
    let (old, new) = (&update.old, &update.new);
    let target = ClaudeHooksTarget::new(&home.paths, None);
    assert_eq!(target.check_repair(&change, old, new), Ok(()));

    let mut value: Value = serde_json::from_str(change.after.as_deref().unwrap()).unwrap();
    value["model"] = Value::from("changed");
    change.after = Some(serde_json::to_string_pretty(&value).unwrap());
    assert!(matches!(
        target.check_repair(&change, old, new),
        Err(InstallError::Unexpected { .. })
    ));
}

/// The repairs list keeps the newest repairs only.
#[test]
fn the_repairs_list_keeps_the_newest() {
    use super::super::repairs::KEEP;

    let home = Home::new();
    let log = RepairLog::new(home.paths.markers_dir().join("repairs.json"));
    let repair = |at_ms| Repair {
        at_ms,
        path: home.settings(),
        targets: vec!["claude-code-hooks".to_owned()],
        kind: crate::installer::ChangeKind::Modify,
        backup: None,
        written: format!("{at_ms}"),
    };
    for at in 0..KEEP as u64 + 10 {
        log.record_launch(&[repair(at)]).unwrap();
    }
    let list = log.load().unwrap();
    assert_eq!(list.len(), KEEP);
    assert_eq!(list[0].at_ms, 10);
    assert_eq!(log.last_launch().unwrap().len(), 1);
    assert_eq!(
        super::mode(&home.paths.markers_dir().join("repairs.json")),
        0o600
    );
}

/// Points the hooks at an old guard path, as a stale install or something reverting a repair
/// would.
fn make_stale(home: &Home) {
    let guard = home.paths.guard().to_string_lossy().into_owned();
    home.write_settings(
        &home
            .read_settings()
            .replace(&guard, "/Users/old/.nakama/bin/nakama-hook"),
    );
}

/// Something undoes a repair after every launch: the next launch reports it instead of making
/// the same repair again (which would overwrite the backup and fill the list). After a launch
/// that needed no repair, a new drift is repaired again.
#[test]
fn a_repair_undone_since_the_last_launch_is_reported_not_repeated() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    make_stale(&home);
    assert_eq!(integration.repair_on_launch().repaired.len(), 1);
    let backup = fs::read(crate::installer::files::backup_path(&home.settings())).unwrap();

    make_stale(&home);
    let reverted = home.read_settings();
    let launch = integration.repair_on_launch();
    assert!(
        matches!(launch.error, Some(InstallError::Recurring { .. })),
        "{launch:?}"
    );
    assert_eq!(home.read_settings(), reverted, "not repaired again");
    assert_eq!(
        fs::read(crate::installer::files::backup_path(&home.settings())).unwrap(),
        backup,
        "the backup is kept"
    );
    assert_eq!(integration.repairs().unwrap().len(), 1);
    // Still reported on the launch after.
    assert!(matches!(
        integration.repair_on_launch().error,
        Some(InstallError::Recurring { .. })
    ));

    // The user fixes it (a Connect); a later drift is repaired once more.
    run(&integration, Action::Connect);
    assert!(integration.repair_on_launch().error.is_none());
    make_stale(&home);
    let launch = integration.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1);
}

/// A write by another program between the plan's check and the rename (Claude Code migrating its
/// settings as it starts) is not overwritten: the apply stops with `Changed`.
#[test]
fn a_write_just_before_the_rename_is_not_overwritten() {
    let home = Home::new();
    home.write_settings(&fixture("user-hooks.json"));
    let integration = home.claude_code();
    let plan = integration.plan(Action::Connect).unwrap();
    let settings = home.settings();
    let concurrent = "{\"model\": \"from another program\"}\n";
    let result = integration.apply_with(&plan, &mut |temp| {
        if temp.to_string_lossy().contains("settings.json") {
            fs::write(&settings, concurrent)?;
        }
        Ok(())
    });
    assert!(
        matches!(result, Err(InstallError::Changed { .. })),
        "{result:?}"
    );
    assert_eq!(home.read_settings(), concurrent);
}

/// The launch check plans again when a file changes under it, a few times, then gives up
/// without writing over the other program.
#[test]
fn the_launch_check_retries_a_file_that_changed_then_gives_up() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    make_stale(&home);
    let settings = home.settings();

    // Changed once: the second attempt repairs it.
    let mut writes = 0;
    let launch = integration.repair_on_launch_with(&mut |temp| {
        if writes == 0 && temp.to_string_lossy().contains("settings.json") {
            writes += 1;
            let text = fs::read_to_string(&settings)?;
            fs::write(&settings, format!("{text}\n"))?;
        }
        Ok(())
    });
    assert_eq!(launch.error, None);
    assert_eq!(writes, 1);
    assert!(!home.read_settings().contains("/Users/old/"));

    // Changed every time: three attempts, then the error, and the other program's text stays.
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    make_stale(&home);
    let settings = home.settings();
    let mut attempts = 0;
    let launch = integration.repair_on_launch_with(&mut |temp| {
        if temp.to_string_lossy().contains("settings.json") {
            attempts += 1;
            let text = fs::read_to_string(&settings)?;
            fs::write(&settings, format!("{text} "))?;
        }
        Ok(())
    });
    assert!(
        matches!(launch.error, Some(InstallError::Changed { .. })),
        "{launch:?}"
    );
    assert_eq!(attempts, 3);
    assert!(home.read_settings().contains("/Users/old/"));
}

/// Another Nakama build the guard runs is still there (a development build, another copy):
/// repair leaves the guard pointing at it and reports it.
#[test]
fn repair_never_moves_the_hooks_away_from_a_working_build() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    let other = home.dir.path().join("Other.app/Contents/MacOS/nakama");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    let mut other_paths = home.paths.clone();
    other_paths.helper = other.clone();
    run(
        &Integration::claude_code(&other_paths, None),
        Action::Connect,
    );
    let guard = fs::read_to_string(home.paths.guard()).unwrap();

    let this = home.claude_code();
    let launch = this.repair_on_launch();
    assert_eq!(launch.error, None);
    assert!(launch.repaired.is_empty());
    assert_eq!(fs::read_to_string(home.paths.guard()).unwrap(), guard);
    assert_eq!(launch.health.targets[0].state, TargetState::Connected);
    assert_eq!(
        launch.health.targets[0].findings,
        [Finding::OtherHelper {
            target: GuardTarget::ID,
            helper: other.clone(),
        }]
    );

    // Once that build is gone, repair points the guard here.
    fs::remove_file(&other).unwrap();
    let launch = this.repair_on_launch();
    assert_eq!(launch.repaired.len(), 1);
    assert_eq!(
        fs::read_to_string(home.paths.guard()).unwrap(),
        guard_script(&home.paths.helper)
    );
}

/// A build running from a disk image or an App Translocation copy never becomes the guard's
/// helper on a repair: that place goes away. The integration needs attention instead.
#[test]
fn repair_never_points_the_guard_at_a_temporary_place() {
    for helper in [
        "/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama",
        "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Nakama.app/Contents/MacOS/nakama",
    ] {
        let home = Home::new();
        run(&home.claude_code(), Action::Connect);
        let guard = fs::read_to_string(home.paths.guard()).unwrap();
        let mut paths = home.paths.clone();
        paths.helper = std::path::PathBuf::from(helper);
        let integration = Integration::claude_code(&paths, None);

        let launch = integration.repair_on_launch();
        assert!(launch.repaired.is_empty(), "{helper}");
        assert_eq!(fs::read_to_string(home.paths.guard()).unwrap(), guard);
        assert_eq!(launch.health.targets[0].state, TargetState::NeedsRepair);
        assert_eq!(
            launch.health.targets[0].findings,
            [Finding::TemporaryLocation {
                target: GuardTarget::ID,
                helper: paths.helper.clone(),
            }]
        );

        // Not a deleted guard either.
        fs::remove_file(home.paths.guard()).unwrap();
        assert!(integration.repair_on_launch().repaired.is_empty());
        assert!(!home.paths.guard().exists());
    }
}

#[test]
fn the_guards_helper_is_read_back() {
    use super::super::guard::guard_helper;

    for helper in [
        "/Applications/Nakama.app/Contents/MacOS/nakama",
        "/a b/it's/nakama",
    ] {
        let helper = std::path::Path::new(helper);
        assert_eq!(guard_helper(&guard_script(helper)).as_deref(), Some(helper));
    }
    assert_eq!(guard_helper("#!/bin/sh\necho mine\n"), None);
}

/// Connect from a disk image or an App Translocation copy is refused: the hooks would run a
/// helper that disappears. Nothing is written.
#[test]
fn connect_from_a_temporary_place_is_refused() {
    for helper in [
        "/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama",
        "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Nakama.app/Contents/MacOS/nakama",
    ] {
        let home = Home::new();
        home.write_settings(&fixture("user-hooks.json"));
        let original = home.read_settings();
        let mut paths = home.paths.clone();
        paths.helper = std::path::PathBuf::from(helper);
        let integration = Integration::claude_code(&paths, None);
        assert!(
            matches!(
                integration.plan(Action::Connect),
                Err(InstallError::TemporaryLocation { ref path }) if path == &paths.helper
            ),
            "{helper}"
        );
        assert_eq!(home.read_settings(), original);
        assert!(!home.paths.guard().exists());
        assert!(!home.paths.support_dir.exists());
    }
}

/// An app on an external drive's own Applications folder stays put: Connect and repair point the
/// guard at it.
#[test]
fn an_app_in_an_external_drives_applications_is_not_temporary() {
    let home = Home::new();
    run(&home.claude_code(), Action::Connect);
    let mut paths = home.paths.clone();
    paths.helper =
        std::path::PathBuf::from("/Volumes/External/Applications/Nakama.app/Contents/MacOS/nakama");
    let external = Integration::claude_code(&paths, None);

    // The guard's helper (in the test directory) does not exist, so repair moves it there.
    let launch = external.repair_on_launch();
    assert_eq!(launch.error, None);
    assert_eq!(launch.repaired.len(), 1);
    assert_eq!(
        fs::read_to_string(home.paths.guard()).unwrap(),
        guard_script(&paths.helper)
    );
    assert!(external.plan(Action::Connect).is_ok());
}
