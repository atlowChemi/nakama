//! Backups (AC-3), atomic writes (AC-7) and re-planning when a file changed since the preview
//! (FR-1).

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use super::super::files::{self, backup_path, restore_backup, write_atomic};
use super::super::{Action, ChangeKind, ClaudeHooksTarget, GuardTarget, InstallError, Integration};
use super::{Home, fixture, mode, run};

/// AC-3: just before each file is renamed into place, its backup already holds the old bytes.
#[test]
fn a_backup_exists_before_each_write() {
    let home = Home::new();
    let original = fixture("real-shape.json");
    home.write_settings(&original);
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    let connected = home.read_settings();

    // Repair after the app moved rewrites the guard script; Disconnect rewrites the settings and
    // removes the guard script.
    let moved = home.dir.path().join("Moved.app/Contents/MacOS/nakama");
    let mut paths = home.paths.clone();
    paths.helper = moved;
    for (integration, action) in [
        (Integration::claude_code(&paths, None), Action::Repair),
        (home.claude_code(), Action::Disconnect),
    ] {
        let plan = integration.plan(action).unwrap();
        assert!(!plan.changes.is_empty());
        let mut seen = Vec::new();
        integration
            .apply_with(&plan, &mut |_| {
                let change = &plan.changes[seen.len()];
                seen.push(change.path.clone());
                // Removing the guard script, Nakama's own file, removes its backup too.
                if change.kind == ChangeKind::Delete && change.path == home.paths.guard() {
                    assert_eq!(change.backup, None);
                    assert!(!backup_path(&change.path).exists());
                    return Ok(());
                }
                let backup = change
                    .backup
                    .as_ref()
                    .expect("an existing file is backed up");
                assert_eq!(
                    fs::read_to_string(backup).unwrap(),
                    change.before.clone().unwrap()
                );
                assert_eq!(mode(backup), change.snapshot.mode);
                Ok(())
            })
            .unwrap();
        assert_eq!(seen.len(), plan.changes.len(), "{action:?}");
    }
    // After Disconnect the backups hold the files as Disconnect found them.
    assert_eq!(
        fs::read_to_string(backup_path(&home.settings())).unwrap(),
        connected
    );
    // Nothing of the guard script is left, its backup included.
    assert!(!home.paths.guard().exists());
    assert!(!backup_path(&home.paths.guard()).exists());
    assert!(
        fs::read_dir(home.paths.guard().parent().unwrap())
            .unwrap()
            .next()
            .is_none()
    );
    assert_eq!(home.read_settings(), original);
}

/// AC-3: restoring gives back exactly the backup, mode included.
#[test]
fn restoring_returns_the_exact_backup() {
    let home = Home::new();
    let original = fixture("tabs-crlf.json");
    home.write_settings(&original);
    fs::set_permissions(home.settings(), fs::Permissions::from_mode(0o640)).unwrap();
    run(&home.claude_code(), Action::Connect);
    assert_ne!(home.read_settings(), original);
    assert_eq!(mode(&home.settings()), 0o640, "the mode is kept");
    restore_backup(&home.settings()).unwrap();
    assert_eq!(home.read_settings(), original);
    assert_eq!(mode(&home.settings()), 0o640);
}

/// Q36: a 0600 file stays 0600, and so does its backup.
#[test]
fn a_private_file_and_its_backup_stay_private() {
    let home = Home::new();
    home.write_settings(&fixture("no-hooks.json"));
    fs::set_permissions(home.settings(), fs::Permissions::from_mode(0o600)).unwrap();
    run(&home.claude_code(), Action::Connect);
    assert_eq!(mode(&home.settings()), 0o600);
    assert_eq!(mode(&backup_path(&home.settings())), 0o600);
    run(&home.claude_code(), Action::Disconnect);
    assert_eq!(mode(&home.settings()), 0o600);
    assert_eq!(mode(&home.paths.markers_dir()), 0o700);
}

/// AC-7: a failure between writing the temporary file and the rename leaves the old file whole,
/// and no temporary file behind.
#[test]
fn an_atomic_write_survives_a_failure_before_the_rename() {
    let home = Home::new();
    let path = home.settings();
    fs::write(&path, "{\"old\": true}\n").unwrap();
    let error = write_atomic(&path, b"{\"new\": true}\n", 0o644, &mut |temp| {
        assert_eq!(fs::read(temp).unwrap(), b"{\"new\": true}\n");
        Err(io::Error::other("injected"))
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "injected");
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"old\": true}\n");
    assert_eq!(entries(&home.paths.claude_config_dir), ["settings.json"]);
}

/// AC-7: a crash (here a panic that skips all cleanup) between the temporary write and the rename
/// leaves the old file whole; the next write replaces the leftover temporary file.
#[test]
fn an_atomic_write_survives_a_crash_before_the_rename() {
    let home = Home::new();
    let path = home.settings();
    fs::write(&path, "{\"old\": true}\n").unwrap();
    let crashed = catch_unwind(AssertUnwindSafe(|| {
        write_atomic(&path, b"{\"new\": tr", 0o644, &mut |_| panic!("crash")).unwrap();
    }));
    assert!(crashed.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"old\": true}\n");
    assert_eq!(
        entries(&home.paths.claude_config_dir),
        [".settings.json.nakama-tmp", "settings.json"]
    );
    write_atomic(&path, b"{\"new\": true}\n", 0o644, &mut |_| Ok(())).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"new\": true}\n");
    assert_eq!(entries(&home.paths.claude_config_dir), ["settings.json"]);
}

/// A failure while applying a plan leaves every file whole, and the failed target's marker as it
/// was.
#[test]
fn a_failed_apply_keeps_files_whole_and_the_old_marker() {
    let home = Home::new();
    let original = fixture("user-hooks.json");
    home.write_settings(&original);
    let integration = home.claude_code();
    let plan = integration.plan(Action::Connect).unwrap();
    let settings = home.settings();
    let error = integration
        .apply_with(&plan, &mut |temp| {
            if temp.file_name().unwrap() == ".settings.json.nakama-tmp" {
                Err(io::Error::other("disk full"))
            } else {
                Ok(())
            }
        })
        .unwrap_err();
    assert!(matches!(error, InstallError::Io { .. }), "{error:?}");
    assert_eq!(fs::read_to_string(&settings).unwrap(), original);
    assert!(!integration.markers.path(ClaudeHooksTarget::ID).exists());
    // The guard script, written first, is in place and recorded; a new plan finishes the job.
    assert!(home.paths.guard().exists());
    assert!(integration.markers.path(GuardTarget::ID).exists());
    let retry = integration.plan(Action::Connect).unwrap();
    assert_eq!(retry.changes.len(), 1);
    integration.apply(&retry).unwrap();
}

/// FR-1: a file that changed after the preview stops the apply before anything is written; a new
/// plan includes the change.
#[test]
fn a_file_changed_since_the_preview_is_planned_again() {
    let home = Home::new();
    home.write_settings(&fixture("no-hooks.json"));
    let integration = home.claude_code();
    let plan = integration.plan(Action::Connect).unwrap();
    let edited = fixture("no-hooks.json").replacen('{', "{\n  \"model\": \"opus\",", 1);
    home.write_settings(&edited);
    let error = integration.apply(&plan).unwrap_err();
    assert_eq!(
        error,
        InstallError::Changed {
            path: home.settings()
        }
    );
    assert_eq!(home.read_settings(), edited);
    assert!(!home.paths.guard().exists(), "nothing was written");
    assert!(!home.paths.markers_dir().exists());

    let plan = integration.plan(Action::Connect).unwrap();
    assert_eq!(plan.changes[1].before.as_deref(), Some(edited.as_str()));
    integration.apply(&plan).unwrap();
    assert!(home.read_settings().contains("\"model\": \"opus\""));
}

#[test]
fn a_changed_mode_also_counts_as_changed() {
    let home = Home::new();
    home.write_settings("{}\n");
    let integration = home.claude_code();
    let plan = integration.plan(Action::Connect).unwrap();
    fs::set_permissions(home.settings(), fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(
        integration.apply(&plan),
        Err(InstallError::Changed { .. })
    ));
}

#[test]
fn a_corrupt_marker_is_an_error_not_an_empty_install() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    fs::write(integration.markers.path(ClaudeHooksTarget::ID), "not json").unwrap();
    let error = integration.plan(Action::Disconnect).unwrap_err();
    assert!(matches!(error, InstallError::Marker { .. }), "{error:?}");
}

#[test]
fn snapshots_read_through_links_only_to_regular_files() {
    let home = Home::new();
    let missing = files::read(&home.dir.path().join("nothing")).unwrap();
    assert_eq!(missing.bytes, None);
    let fifo_like = home.dir.path().join("dir");
    fs::create_dir(&fifo_like).unwrap();
    assert!(matches!(
        files::read(&fifo_like),
        Err(InstallError::NotAFile { .. })
    ));
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
