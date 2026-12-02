//! Tests for the installer commands (INS-3). Each runs in its own temporary home: Claude Code's
//! config directory, `~/.nakama` and the support directory are all inside it, so no test reads or
//! writes the real `~/.claude*` or `~/.nakama`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nakama_core::installer::{FileChange, Paths};
use tempfile::TempDir;

use super::{
    ConfirmOutcome, ConnectionState, FileChangeKind, FilePurpose, Installer, InstallerErrorKind,
    LineChange, Review, ReviewAction, ReviewFile, ReviewRow,
};

/// The settings fixtures from INS-1's corpus.
const FIXTURES: &str = "../../../crates/nakama-core/src/installer/json_edit/fixtures/settings";

/// The review the component tests use, generated from [`REVIEW_FIXTURE_SOURCE`].
const REVIEW_FIXTURE: &str = "../src/screens/connect/fixtures/review.json";
const REVIEW_FIXTURE_SOURCE: &str = "user-hooks.json";

/// A stand-in for the user's home in the committed review fixture.
const FIXTURE_HOME: &str = "/Users/me";

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(FIXTURES)
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

struct Home {
    dir: TempDir,
    home: PathBuf,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new().prefix("nki3").tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(home.join(".claude")).unwrap();
        Self { dir, home }
    }

    fn installer(&self) -> Installer {
        self.installer_with(PathBuf::from(
            "/Applications/Nakama.app/Contents/MacOS/nakama",
        ))
    }

    /// An installer whose helper is in this test's directory and does not exist: the launch
    /// check's view of a guard never depends on what is installed on the machine.
    fn installer_here(&self) -> Installer {
        self.installer_with(self.dir.path().join("Nakama.app/Contents/MacOS/nakama"))
    }

    fn installer_with(&self, helper: PathBuf) -> Installer {
        let paths = Paths::for_home(&self.home, helper);
        for path in [
            &paths.claude_config_dir,
            &paths.nakama_dir,
            &paths.support_dir,
        ] {
            assert!(
                path.starts_with(self.dir.path()),
                "{} escapes",
                path.display()
            );
        }
        Installer::new(self.home.clone(), paths)
    }

    fn settings(&self) -> PathBuf {
        self.home.join(".claude/settings.json")
    }

    /// `~/…` as a path in this home.
    fn path(&self, display: &str) -> PathBuf {
        self.home.join(display.strip_prefix("~/").unwrap())
    }

    /// Where the install markers are stored.
    fn markers(&self) -> PathBuf {
        self.home
            .join(nakama_core::store::DATA_DIR)
            .join("installer")
    }

    /// Every file under the home, by path, with its bytes.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.insert(path.clone(), fs::read(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.home, &mut out);
        out
    }
}

/// A file's lines on one side of its diff, folded lines included.
fn side(file: &ReviewFile, skip: LineChange) -> Vec<String> {
    file.rows
        .iter()
        .flat_map(|row| match row {
            ReviewRow::Line { line } => std::slice::from_ref(line),
            ReviewRow::Folded { lines } => lines.as_slice(),
        })
        .filter(|line| line.kind != skip)
        .map(|line| line.text.clone())
        .collect()
}

fn applied(outcome: ConfirmOutcome) -> ConnectionState {
    match outcome {
        ConfirmOutcome::Applied { status } => status.state,
        ConfirmOutcome::Changed { review } => {
            panic!("expected Applied, got a new review {review:?}")
        }
    }
}

/// The file changes of the plan the installer keeps for confirm.
fn kept_changes(installer: &Installer) -> Vec<FileChange> {
    installer
        .lock()
        .as_ref()
        .expect("a kept preview")
        .plan
        .changes
        .clone()
}

/// After a confirm: every file the plan changes holds exactly the plan's bytes (line endings and a
/// missing final newline included), each backup the file's bytes from before, the review showed
/// exactly those files and lines, and no other file changed but the install markers.
fn assert_wrote_exactly_the_preview(
    home: &Home,
    step: &str,
    before: &BTreeMap<PathBuf, Vec<u8>>,
    review: &Review,
    changes: &[FileChange],
) {
    let after = home.files();
    let listed: Vec<PathBuf> = review.files.iter().map(|f| home.path(&f.path)).collect();
    let planned: Vec<PathBuf> = changes.iter().map(|c| c.path.clone()).collect();
    assert_eq!(
        listed, planned,
        "{step}: the review lists the planned files"
    );
    let mut expected: Vec<PathBuf> = Vec::new();
    for (file, change) in review.files.iter().zip(changes) {
        let path = &change.path;
        assert_eq!(
            before.get(path).map(Vec::as_slice),
            change.before.as_deref().map(str::as_bytes),
            "{step}: {} was not what the plan read",
            file.path
        );
        assert_eq!(
            after.get(path).map(Vec::as_slice),
            change.after.as_deref().map(str::as_bytes),
            "{step}: {} is not byte for byte what the plan previewed",
            file.path
        );
        let lines = |bytes: Option<&Vec<u8>>| -> Vec<String> {
            bytes.map_or_else(Vec::new, |b| {
                String::from_utf8(b.clone())
                    .unwrap()
                    .lines()
                    .map(str::to_owned)
                    .collect()
            })
        };
        assert_eq!(
            side(file, LineChange::Added),
            lines(before.get(path)),
            "{step}: {}",
            file.path
        );
        assert_eq!(
            side(file, LineChange::Removed),
            lines(after.get(path)),
            "{step}: {}",
            file.path
        );
        expected.push(path.clone());
        if let Some(backup) = &file.backup {
            assert_eq!(
                after.get(&home.path(backup)).map(Vec::as_slice),
                change.before.as_deref().map(str::as_bytes),
                "{step}: the backup of {}",
                file.path
            );
            expected.push(home.path(backup));
        } else if change.after.is_none() {
            // Nakama's own file, removed with its backup.
            expected.push(nakama_core::installer::files::backup_path(path));
        }
    }
    let markers = home.markers();
    for path in after.keys().chain(before.keys()) {
        if before.get(path) != after.get(path) && !path.starts_with(&markers) {
            assert!(
                expected.contains(path),
                "{step}: {} changed but was not previewed",
                path.display()
            );
        }
    }
}

/// PRD 05 AC-1, AC-2, AC-9 and FR-1 for the hooks target: Connect writes exactly the files and bytes
/// the preview showed, and touches nothing else but backups and markers; Disconnect does the same
/// with its own preview and gives every original file back byte for byte. (AC-8, a session
/// landing after Connect, is `crates/nakama-helper/tests/connect.rs`.)
#[test]
fn connect_writes_exactly_the_preview_and_disconnect_restores_every_byte() {
    for name in [
        "user-hooks.json",
        "real-shape.json",
        "tabs-crlf.json",
        "empty-object.json",
        "empty-object-no-final-newline.json",
        "four-spaces.json",
        "compact.json",
        "",
    ] {
        let home = Home::new();
        if !name.is_empty() {
            fs::write(home.settings(), fixture(name)).unwrap();
        }
        let installer = home.installer();
        assert_eq!(
            installer.status().state,
            ConnectionState::NotConnected,
            "{name}"
        );
        let original = home.files();

        let review = installer.preview(ReviewAction::Connect).unwrap();
        assert_eq!(
            home.files(),
            original,
            "{name}: the preview wrote something"
        );
        assert_eq!(
            review.added,
            review.files.iter().map(|f| f.added).sum::<u32>(),
            "{name}"
        );
        let changes = kept_changes(&installer);
        assert_eq!(
            applied(installer.confirm(&review.id).unwrap()),
            ConnectionState::Connected
        );
        assert_wrote_exactly_the_preview(
            &home,
            &format!("{name} connect"),
            &original,
            &review,
            &changes,
        );
        let markers = home.markers();

        let connected = home.files();
        let review = installer.preview(ReviewAction::Disconnect).unwrap();
        assert!(review.files.iter().all(|f| f.removed > 0), "{name}");
        let changes = kept_changes(&installer);
        assert_eq!(
            applied(installer.confirm(&review.id).unwrap()),
            ConnectionState::NotConnected
        );
        assert_wrote_exactly_the_preview(
            &home,
            &format!("{name} disconnect"),
            &connected,
            &review,
            &changes,
        );
        let disconnected = home.files();
        for (path, bytes) in &original {
            assert_eq!(
                disconnected.get(path),
                Some(bytes),
                "{name}: {}",
                path.display()
            );
        }
        let left: Vec<&PathBuf> = disconnected
            .keys()
            .filter(|p| !original.contains_key(*p))
            .filter(|p| !p.starts_with(&markers))
            .collect();
        // Only settings.json's backup stays (PRD 05 FR-3); the guard script and its backup go.
        let backup = home.home.join(".claude/settings.json.nakama-backup");
        assert!(
            left.iter().all(|p| **p == backup),
            "{name}: left behind {left:?}"
        );
    }
}

#[test]
fn the_review_lists_files_with_purposes_counts_and_backups() {
    let home = Home::new();
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    let review = home.installer().preview(ReviewAction::Connect).unwrap();

    assert_eq!(review.integration, "Claude Code");
    assert!(review.installed);
    let summary: Vec<_> = review
        .files
        .iter()
        .map(|f| {
            (
                f.path.as_str(),
                f.purposes.clone(),
                f.kind,
                f.backup.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "~/.nakama/bin/nakama-hook",
                vec![FilePurpose::GuardScript],
                FileChangeKind::Create,
                None
            ),
            (
                "~/.claude/settings.json",
                vec![FilePurpose::Hooks],
                FileChangeKind::Modify,
                Some("~/.claude/settings.json.nakama-backup")
            ),
        ]
    );
    let settings = &review.files[1];
    assert!(settings.added > 0);
    assert_eq!(settings.removed, 0);
    assert!(
        settings
            .rows
            .iter()
            .any(|r| matches!(r, ReviewRow::Folded { lines } if lines.len() > 3)),
        "unchanged lines far from a change fold"
    );
    assert_eq!(
        (review.added, review.removed),
        (review.files[0].added + settings.added, 0)
    );
}

/// PRD 05 FR-1: a file written between preview and confirm is not overwritten; the confirm
/// returns the new preview, and confirming that one connects.
#[test]
fn a_file_changed_since_the_preview_is_previewed_again() {
    let home = Home::new();
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    let installer = home.installer();
    let first = installer.preview(ReviewAction::Connect).unwrap();

    let edited = fixture("user-hooks.json").replace("say done", "say finished");
    fs::write(home.settings(), &edited).unwrap();
    let before = home.files();
    let ConfirmOutcome::Changed { review } = installer.confirm(&first.id).unwrap() else {
        panic!("a changed file must be previewed again");
    };
    assert_eq!(home.files(), before, "nothing is written");
    assert_ne!(review.id, first.id);
    let settings = review
        .files
        .iter()
        .find(|f| f.path == "~/.claude/settings.json")
        .unwrap();
    assert!(
        side(settings, LineChange::Added)
            .iter()
            .any(|l| l.contains("say finished"))
    );

    assert_eq!(
        installer.confirm(&first.id).unwrap_err().kind,
        InstallerErrorKind::Expired,
        "the old preview is gone"
    );
    assert_eq!(
        applied(installer.confirm(&review.id).unwrap()),
        ConnectionState::Connected
    );
    assert!(
        fs::read_to_string(home.settings())
            .unwrap()
            .contains("say finished")
    );
}

#[test]
fn only_the_newest_preview_can_be_confirmed() {
    let home = Home::new();
    let installer = home.installer();
    let first = installer.preview(ReviewAction::Connect).unwrap();
    let second = installer.preview(ReviewAction::Connect).unwrap();
    assert_eq!(
        installer.confirm(&first.id).unwrap_err().kind,
        InstallerErrorKind::Expired
    );

    installer.cancel(&second.id);
    assert_eq!(
        installer.confirm(&second.id).unwrap_err().kind,
        InstallerErrorKind::Expired
    );
    assert!(!home.settings().exists(), "nothing was written");
    assert_eq!(installer.status().state, ConnectionState::NotConnected);
}

#[test]
fn errors_name_the_file_relative_to_home() {
    let home = Home::new();
    fs::write(home.settings(), "{ // a comment\n}\n").unwrap();
    let error = home.installer().preview(ReviewAction::Connect).unwrap_err();
    assert_eq!(error.kind, InstallerErrorKind::NotStrictJson);
    assert_eq!(error.path.as_deref(), Some("~/.claude/settings.json"));
    assert!(
        error
            .message
            .starts_with("~/.claude/settings.json is not plain JSON"),
        "{}",
        error.message
    );
}

#[test]
fn a_missing_claude_directory_is_reported_as_not_installed() {
    let home = Home::new();
    fs::remove_dir(home.home.join(".claude")).unwrap();
    let installer = home.installer();
    assert!(!installer.status().installed);
    assert!(!installer.preview(ReviewAction::Connect).unwrap().installed);
}

/// Writes the review the component tests render (`src/screens/connect/fixtures/review.json`):
/// Connect over the `user-hooks.json` settings fixture, with the temporary home written as
/// `/Users/me`. Fails when the committed file is stale; `pnpm codegen` rewrites it.
#[test]
fn committed_review_fixture_is_up_to_date() {
    let home = Home::new();
    fs::write(home.settings(), fixture(REVIEW_FIXTURE_SOURCE)).unwrap();
    let mut review: Review = home.installer().preview(ReviewAction::Connect).unwrap();
    review.id = "connect-fixture".to_owned();
    let json = serde_json::to_string_pretty(&review).unwrap() + "\n";
    let json = json.replace(&home.home.display().to_string(), FIXTURE_HOME);
    assert!(!json.contains(&home.dir.path().display().to_string()));

    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join(REVIEW_FIXTURE);
    let update = std::env::var_os("NAKAMA_UPDATE_BINDINGS").is_some_and(|value| value == "1");
    if update && std::env::var_os("CI").is_none() {
        fs::create_dir_all(committed.parent().unwrap()).unwrap();
        fs::write(&committed, json).unwrap();
        return;
    }
    let current = fs::read_to_string(&committed).unwrap_or_default();
    assert!(
        current == json,
        "src/screens/connect/fixtures/review.json is stale: run `pnpm codegen` and commit it"
    );
}

/// Connects `home` with the `user-hooks.json` fixture and returns the installer.
fn connected(home: &Home) -> Installer {
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    let installer = home.installer_here();
    let review = installer.preview(ReviewAction::Connect).unwrap();
    assert_eq!(
        applied(installer.confirm(&review.id).unwrap()),
        ConnectionState::Connected
    );
    installer
}

/// Nakama's entries are in the files but its markers are gone: Connect changes no file, but its
/// plan records the entries again, so it is not empty and can be confirmed.
#[test]
fn a_connect_that_only_records_markers_can_be_confirmed() {
    let home = Home::new();
    let installer = connected(&home);
    fs::remove_dir_all(home.markers()).unwrap();
    assert_eq!(installer.status().state, ConnectionState::NotConnected);
    let files = home.files();

    let review = installer.preview(ReviewAction::Connect).unwrap();
    assert!(review.files.is_empty());
    assert!(!review.empty, "a markers-only plan is not empty");
    assert_eq!(
        applied(installer.confirm(&review.id).unwrap()),
        ConnectionState::Connected
    );
    let markers = home.markers();
    let after = home.files();
    assert!(
        after
            .keys()
            .chain(files.keys())
            .filter(|p| files.get(*p) != after.get(*p))
            .all(|p| p.starts_with(&markers)),
        "only markers were written"
    );
    assert!(installer.preview(ReviewAction::Connect).unwrap().empty);
}

/// Nakama's entries are gone from the files but still recorded: Disconnect changes no file, but
/// its plan clears the markers, so it is not empty and can be confirmed.
#[test]
fn a_disconnect_that_only_clears_markers_can_be_confirmed() {
    let home = Home::new();
    let installer = connected(&home);
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    fs::remove_file(home.home.join(".nakama/bin/nakama-hook")).unwrap();
    assert_ne!(installer.status().state, ConnectionState::NotConnected);

    let review = installer.preview(ReviewAction::Disconnect).unwrap();
    assert!(review.files.is_empty(), "{:?}", review.files);
    assert!(!review.empty, "a markers-only plan is not empty");
    assert_eq!(
        applied(installer.confirm(&review.id).unwrap()),
        ConnectionState::NotConnected
    );
    assert!(installer.preview(ReviewAction::Disconnect).unwrap().empty);
}

/// A Connect whose write fails halfway (the guard script written, settings.json not) still
/// changed the state: the status announced after it is read again, so the menu offers Disconnect
/// and Home stops saying "Nothing connected".
#[test]
fn a_confirm_that_fails_halfway_announces_the_new_status() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    let installer = home.installer();
    let review = installer.preview(ReviewAction::Connect).unwrap();
    let claude = home.home.join(".claude");
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o500)).unwrap();
    let result = installer.confirm(&review.id);
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(result.as_ref().unwrap_err().kind, InstallerErrorKind::Io);
    assert!(
        home.home.join(".nakama/bin/nakama-hook").exists(),
        "the guard was written first"
    );
    let status = installer
        .status_after(&result)
        .expect("a failed write is announced");
    assert_eq!(status.state, ConnectionState::NeedsRepair);
    assert!(super::menu::items_for(status.state).contains(&ReviewAction::Disconnect));

    let expired = installer.confirm(&review.id);
    assert_eq!(
        expired.as_ref().unwrap_err().kind,
        InstallerErrorKind::Expired
    );
    assert_eq!(
        installer.status_after(&expired),
        None,
        "an expired preview wrote nothing"
    );
}

/// `installer_cancel` is async (it runs on the blocking pool, not the main thread) and drops the
/// preview.
#[test]
fn the_cancel_command_drops_the_preview_off_the_main_thread() {
    use tauri::Manager;

    let home = Home::new();
    let installer = std::sync::Arc::new(home.installer());
    let app = tauri::test::mock_app();
    app.manage(super::InstallerState(Some(std::sync::Arc::clone(
        &installer,
    ))));
    let review = installer.preview(ReviewAction::Connect).unwrap();

    tauri::async_runtime::block_on(super::installer_cancel(app.state(), review.id.clone()))
        .unwrap();
    assert_eq!(
        installer.confirm(&review.id).unwrap_err().kind,
        InstallerErrorKind::Expired
    );
}

/// A development build started with `NAKAMA_PROBE_EXTRA_HOOKS=1` names the switch and the extra
/// hooks on a Connect review, whose diff adds them; a Disconnect review, and any other build, has
/// no such note (HKH-P1b).
/// Only `NAKAMA_PROBE_EXTRA_HOOKS=1` turns the probe's extra hooks on.
#[cfg(debug_assertions)]
#[test]
fn the_probe_switch_takes_only_1() {
    use std::ffi::OsStr;

    use super::probe_switch_on;

    assert!(probe_switch_on(Some(OsStr::new("1"))));
    for value in ["", "0", "true", "yes", " 1", "1 ", "01", "on"] {
        assert!(!probe_switch_on(Some(OsStr::new(value))), "{value:?}");
    }
    assert!(!probe_switch_on(None));
}

/// The release app has no probe switch: the variable's name is nowhere in its binary. Builds the
/// release app (slow), so CI runs it in its own step.
#[test]
#[ignore = "builds the release app (slow); CI runs it in its own step"]
fn release_app_has_no_probe_switch() {
    const NEEDLE: &str = "NAKAMA_PROBE_EXTRA_HOOKS";
    #[cfg(debug_assertions)]
    assert_eq!(
        super::PROBE_EXTRA_HOOKS_ENV,
        NEEDLE,
        "the needle is the switch's name"
    );
    // The workspace's own target folder, so CI's cache keeps the release build between runs.
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
    let status = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "nakama-desktop",
            "--target-dir",
        ])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    let release = fs::read(target.join("release/nakama-desktop")).unwrap();
    assert!(
        !release
            .windows(NEEDLE.len())
            .any(|window| window == NEEDLE.as_bytes()),
        "{NEEDLE} found in the release app"
    );
}

#[cfg(debug_assertions)]
#[test]
fn the_probe_switch_is_named_on_a_connect_review() {
    use super::PROBE_EXTRA_HOOKS_ENV;
    use nakama_core::installer::targets::claude_hooks::PROBE_EXTRA_EVENTS;

    let home = Home::new();
    let plain = home.installer().preview(ReviewAction::Connect).unwrap();
    assert_eq!(plain.probe_hooks, None);

    let installer = home.installer().with_probe_extra_hooks(true);
    let review = installer.preview(ReviewAction::Connect).unwrap();
    let note = review.probe_hooks.clone().expect("a note");
    assert_eq!(note.variable, PROBE_EXTRA_HOOKS_ENV);
    assert_eq!(note.events, PROBE_EXTRA_EVENTS);
    let added: Vec<&str> = review
        .files
        .iter()
        .flat_map(|file| &file.rows)
        .filter_map(|row| match row {
            ReviewRow::Line { line } if line.kind == LineChange::Added => Some(line.text.as_str()),
            _ => None,
        })
        .collect();
    for event in PROBE_EXTRA_EVENTS {
        assert!(
            added
                .iter()
                .any(|text| text.contains(&format!("\"{event}\""))),
            "{event} is in the diff"
        );
    }
    installer.confirm(&review.id).unwrap();
    assert_eq!(
        installer
            .preview(ReviewAction::Disconnect)
            .unwrap()
            .probe_hooks,
        None
    );
}

/// A development build pointed at the real home warns on every review (the maintainer's decision
/// on dev builds): which settings it edits, the debug helper the hooks run, and where the install
/// records go. Other builds, and the sandbox, carry no warning.
#[test]
fn a_dev_build_on_the_real_home_warns_on_every_review() {
    let home = Home::new();
    assert_eq!(
        home.installer()
            .preview(ReviewAction::Connect)
            .unwrap()
            .dev_warning,
        None
    );

    let installer = home.installer().warning_dev_build(true);
    for action in [ReviewAction::Connect, ReviewAction::Disconnect] {
        let warning = installer
            .preview(action)
            .unwrap()
            .dev_warning
            .expect("a warning");
        assert_eq!(warning.settings, "~/.claude/settings.json");
        assert_eq!(
            warning.helper,
            "/Applications/Nakama.app/Contents/MacOS/nakama"
        );
        assert_eq!(
            warning.records,
            format!("~/{}/installer", nakama_core::store::DATA_DIR)
        );
    }
}

/// `home`'s installer with the helper somewhere else: the app moved since Connect.
fn moved(home: &Home) -> Installer {
    let helper = home
        .dir
        .path()
        .join("Applications/Moved.app/Contents/MacOS/nakama");
    Installer::new(home.home.clone(), Paths::for_home(&home.home, helper))
}

/// The app moved: the launch check repairs the guard script, and the status it ends with says
/// which file it repaired, with `~`.
#[test]
fn the_launch_check_repairs_a_moved_app_and_reports_it() {
    let home = Home::new();
    connected(&home);
    let installer = moved(&home);
    assert_eq!(installer.status().state, ConnectionState::NeedsRepair);
    assert_eq!(installer.status().launch, None, "not checked yet");

    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::Connected);
    let launch = status.launch.expect("checked");
    assert_eq!(launch.repaired, ["~/.nakama/bin/nakama-hook"]);
    assert_eq!(launch.problem, None);
    assert!(
        home.path("~/.nakama/bin/nakama-hook.nakama-backup")
            .exists()
    );
    assert_eq!(installer.settled_status().launch, Some(launch));
}

/// An entry the user removed is listed in the status and not re-added by the launch check.
#[test]
fn the_status_lists_entries_the_user_removed() {
    let home = Home::new();
    let installer = connected(&home);
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.settings()).unwrap()).unwrap();
    value["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("Notification");
    let edited = serde_json::to_string_pretty(&value).unwrap();
    fs::write(home.settings(), &edited).unwrap();

    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::Connected);
    assert_eq!(status.removed, ["Notification"]);
    assert_eq!(status.launch.unwrap().repaired, Vec::<String>::new());
    assert_eq!(fs::read_to_string(home.settings()).unwrap(), edited);
}

/// A guard script the user replaced is not repaired: the status says why, naming the file with
/// `~`, and nothing is written.
#[test]
fn the_launch_check_reports_a_file_it_would_not_repair() {
    let home = Home::new();
    let installer = connected(&home);
    let guard = home.path("~/.nakama/bin/nakama-hook");
    fs::write(&guard, "#!/bin/sh\nexit 0\n").unwrap();
    let files = home.files();

    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::NeedsRepair);
    let problem = status.launch.unwrap().problem.expect("a problem");
    assert!(
        problem.starts_with("~/.nakama/bin/nakama-hook is not as Nakama left it"),
        "{problem}"
    );
    assert_eq!(home.files(), files, "nothing written");
}

/// App startup never waits for the launch check: `spawn_launch_check` returns while the check is
/// still waiting (here, for a confirm holding the write lock), and the status reaches `done` once
/// it ran.
#[test]
fn the_launch_check_never_blocks_startup() {
    let home = Home::new();
    connected(&home);
    let installer = std::sync::Arc::new(moved(&home));
    let (send, receive) = std::sync::mpsc::channel();

    let writing = installer.lock();
    let check = super::spawn_launch_check(std::sync::Arc::clone(&installer), move |status| {
        send.send(status).unwrap();
    })
    .unwrap();
    assert!(
        receive
            .recv_timeout(std::time::Duration::from_millis(100))
            .is_err(),
        "the check waits for the write in progress"
    );
    assert!(!check.is_finished());
    drop(writing);

    let status = receive
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    check.join().unwrap();
    assert_eq!(status.state, ConnectionState::Connected);
    assert_eq!(
        status.launch.unwrap().repaired,
        ["~/.nakama/bin/nakama-hook"]
    );
}

/// `installer_status` waits while a write holds the lock (the launch check holds it from app
/// start), so the first status the webview reads already has the check's result.
#[test]
fn the_status_command_waits_for_a_write_in_progress() {
    use tauri::Manager;

    let home = Home::new();
    connected(&home);
    let installer = std::sync::Arc::new(moved(&home));
    let app = tauri::test::mock_app();
    app.manage(super::InstallerState(Some(std::sync::Arc::clone(
        &installer,
    ))));
    let writing = installer.lock();
    let handle = app.handle().clone();
    let status = std::thread::spawn(move || {
        tauri::async_runtime::block_on(super::installer_status(handle.state()))
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!status.is_finished(), "the command waits");
    drop(writing);
    assert!(status.join().unwrap().is_ok());
}

/// A development build on the real home never repairs at launch: it moves nothing to its own
/// helper, says why, and leaves the user to Connect from it, which warns.
#[test]
fn a_dev_build_on_the_real_home_never_repairs_at_launch() {
    let home = Home::new();
    connected(&home);
    let dev = moved(&home).warning_dev_build(true);
    let files = home.files();

    let status = dev.check_on_launch();
    assert_eq!(home.files(), files, "nothing written");
    assert_eq!(status.state, ConnectionState::NeedsRepair);
    let launch = status.launch.unwrap();
    assert!(launch.repaired.is_empty());
    assert_eq!(launch.problem.as_deref(), Some(super::DEV_BUILD_NO_REPAIR));
    assert!(
        dev.preview(ReviewAction::Connect)
            .unwrap()
            .dev_warning
            .is_some()
    );
}

/// The guard runs another build that still works: the launch check leaves it and says so.
#[test]
fn hooks_on_another_working_build_are_reported_not_moved() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new();
    let installer = connected(&home);
    drop(installer);
    // `connected` used the /Applications helper path; make "this" build another one, and give
    // the guard a helper that exists.
    let other = home.dir.path().join("Other.app/Contents/MacOS/nakama");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    let guard = home.path("~/.nakama/bin/nakama-hook");
    fs::write(&guard, nakama_core::installer::guard_script(&other)).unwrap();
    let files = home.files();

    let status = moved(&home).check_on_launch();
    assert_eq!(home.files(), files, "nothing written");
    assert_eq!(status.state, ConnectionState::Connected);
    assert_eq!(status.notices.len(), 1);
    assert!(status.notices[0].starts_with("Claude Code’s hooks run another Nakama build"));
}

/// A file that keeps changing gets its own words, not the review's "changed since the preview".
#[test]
fn a_file_that_kept_changing_is_worded_for_the_launch() {
    let error = nakama_core::installer::InstallError::Changed {
        path: PathBuf::from("/x/.claude/settings.json"),
    };
    // The core's wording is for the review screen; the launch check words it itself.
    assert!(error.to_string().contains("since the preview"));
    let home = Home::new();
    let text = super::launch_problem(error, &home.home);
    assert!(
        text.contains("kept changing while Nakama repaired it"),
        "{text}"
    );
}

/// Writes `text` at `path` in the home, creating its folder.
fn put(home: &Home, display: &str, text: &str) {
    let path = home.path(display);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// AC-6: with `allowManagedHooksOnly` in the managed settings, the Connect preview fails with a
/// message naming the file, nothing is written, and the status lists the block. Disconnect still
/// previews.
#[test]
fn managed_settings_block_connect_and_write_nothing() {
    let home = Home::new();
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    put(
        &home,
        "~/Library/Application Support/ClaudeCode/managed-settings.json",
        r#"{"allowManagedHooksOnly": true}"#,
    );
    let installer = home.installer();
    let files = home.files();

    let error = installer.preview(ReviewAction::Connect).unwrap_err();
    assert_eq!(error.kind, InstallerErrorKind::HooksBlocked);
    assert_eq!(
        error.message,
        "Claude Code is managed: ~/Library/Application Support/ClaudeCode/managed-settings.json \
         sets allowManagedHooksOnly, so only hooks your organization deploys run. Nakama’s hooks \
         would not run, so nothing was connected."
    );
    assert_eq!(home.files(), files, "nothing written");

    let status = installer.status();
    assert_eq!(status.state, ConnectionState::NotConnected);
    assert_eq!(status.blocked.len(), 1);
    assert_eq!(
        status.blocked[0].reason,
        super::HooksBlockedReason::ManagedHooksOnly
    );
    assert_eq!(
        status.blocked[0].source,
        "~/Library/Application Support/ClaudeCode/managed-settings.json"
    );
    assert!(installer.preview(ReviewAction::Disconnect).is_ok());
}

/// The user's own `disableAllHooks`, set after Connect: the integration stays connected, and its
/// status flags it.
#[test]
fn a_block_after_connect_is_flagged_in_the_status() {
    let home = Home::new();
    let installer = connected(&home);
    assert!(installer.status().blocked.is_empty());
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.settings()).unwrap()).unwrap();
    value["disableAllHooks"] = serde_json::Value::Bool(true);
    fs::write(
        home.settings(),
        serde_json::to_string_pretty(&value).unwrap(),
    )
    .unwrap();

    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::Connected);
    assert_eq!(
        status.blocked[0].reason,
        super::HooksBlockedReason::DisabledByUser
    );
    assert_eq!(
        status.blocked[0].message,
        "~/.claude/settings.json sets disableAllHooks, so Claude Code runs no hooks."
    );
}

/// A managed settings file Claude Code cannot parse shows in the status's notices: Claude Code
/// will not start with it.
#[test]
fn an_unparseable_managed_file_is_a_notice() {
    let home = Home::new();
    put(
        &home,
        "~/Library/Application Support/ClaudeCode/managed-settings.json",
        "{\"allowManagedHooksOnly\": tr",
    );
    let status = home.installer().status();
    assert!(status.blocked.is_empty());
    assert_eq!(status.notices.len(), 1);
    assert!(
        status.notices[0].starts_with(
            "Claude Code cannot read its managed settings in \
             ~/Library/Application Support/ClaudeCode/managed-settings.json"
        ),
        "{}",
        status.notices[0]
    );
}

/// `strictPluginOnlyCustomization` covering hooks blocks Connect too, with its own reason.
#[test]
fn plugin_only_customization_blocks_connect() {
    let home = Home::new();
    put(
        &home,
        "~/Library/Application Support/ClaudeCode/managed-settings.json",
        r#"{"strictPluginOnlyCustomization": ["hooks"]}"#,
    );
    let installer = home.installer();
    let error = installer.preview(ReviewAction::Connect).unwrap_err();
    assert_eq!(error.kind, InstallerErrorKind::HooksBlocked);
    assert!(
        error.message.contains("strictPluginOnlyCustomization"),
        "{}",
        error.message
    );
    assert_eq!(
        installer.status().blocked[0].reason,
        super::HooksBlockedReason::PluginOnly
    );
}

/// Connect from a disk image is refused before any review: the error says to move Nakama to
/// Applications, and nothing is written.
#[test]
fn connect_from_a_disk_image_is_refused() {
    let home = Home::new();
    fs::write(home.settings(), fixture("user-hooks.json")).unwrap();
    let installer = home.installer_with(PathBuf::from(
        "/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama",
    ));
    let files = home.files();
    let error = installer.preview(ReviewAction::Connect).unwrap_err();
    assert_eq!(error.kind, InstallerErrorKind::TemporaryLocation);
    assert_eq!(
        error.message,
        "Nakama is running from a temporary location \
         (/Volumes/Nakama/Nakama.app/Contents/MacOS/nakama); move it to Applications first, then \
         connect from there"
    );
    assert_eq!(home.files(), files);
}

/// Points the home's `~/.local/bin/claude` at the native installer's `version`, as an update does.
fn install_claude(home: &Home, version: &str) {
    let real = home.home.join(".local/share/claude/versions").join(version);
    fs::create_dir_all(real.parent().unwrap()).unwrap();
    fs::write(&real, "").unwrap();
    let launcher = home.home.join(".local/bin/claude");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    let _ = fs::remove_file(&launcher);
    std::os::unix::fs::symlink(&real, &launcher).unwrap();
}

fn nakama_events(home: &Home) -> Vec<String> {
    use nakama_core::installer::targets::claude_hooks::is_nakama_group;
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.settings()).unwrap()).unwrap();
    value["hooks"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, groups)| groups.as_array().unwrap().iter().any(is_nakama_group))
        .map(|(event, _)| event.clone())
        .collect()
}

fn connect(installer: &Installer) {
    let review = installer.preview(ReviewAction::Connect).unwrap();
    assert!(matches!(
        installer.confirm(&review.id).unwrap(),
        ConfirmOutcome::Applied { .. }
    ));
}

/// INS-8: the plan follows the installed version. After Claude Code updated, the launch check
/// writes nothing: the status asks for a reviewed Connect, which names the version it plans for.
#[test]
fn a_claude_code_update_waits_for_a_reviewed_connect() {
    let home = Home::new();
    install_claude(&home, "2.1.110");
    let installer = home.installer_here();
    connect(&installer);
    assert!(!nakama_events(&home).contains(&"PostToolUseFailure".to_owned()));

    install_claude(&home, "2.1.332");
    let installer = home.installer_here();
    let before = fs::read_to_string(home.settings()).unwrap();
    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::NeedsRepair, "{status:?}");
    assert!(status.launch.unwrap().repaired.is_empty());
    assert_eq!(fs::read_to_string(home.settings()).unwrap(), before);
    let notices = status.notices.join(" ");
    assert!(
        notices.contains(
            "Claude Code 2.1.332 (~/.local/bin/claude) has hooks Nakama can add: PostToolUseFailure"
        ),
        "{notices}"
    );
    assert!(notices.contains("without a shell"), "{notices}");
    assert_eq!(
        status.planned_for,
        Some(super::PlannedFor {
            version: "2.1.332".to_owned(),
            source: "~/.local/bin/claude".to_owned(),
        })
    );

    let review = installer.preview(ReviewAction::Connect).unwrap();
    assert_eq!(review.planned_for, status.planned_for);
    assert!(matches!(
        installer.confirm(&review.id).unwrap(),
        ConfirmOutcome::Applied { .. }
    ));
    assert!(nakama_events(&home).contains(&"PostToolUseFailure".to_owned()));
    assert_eq!(installer.status().state, ConnectionState::Connected);
}

fn desktop_at(version: (u32, u32, u32)) -> Vec<nakama_core::installer::ClaudeProcess> {
    use nakama_core::installer::{ClaudeCodeVersion, ClaudeKind, ClaudeProcess};
    vec![ClaudeProcess {
        pid: 1,
        kind: ClaudeKind::Desktop,
        version: Some(ClaudeCodeVersion::new(version.0, version.1, version.2)),
        started: None,
        terminal: false,
        from_shell: false,
    }]
}

/// A Claude Desktop agent running an older bundled version: the plan holds for it too (Q45), and
/// the review says so.
#[test]
fn a_running_desktop_agent_holds_the_plan_to_its_version() {
    let home = Home::new();
    install_claude(&home, "2.1.332");
    let installer = home
        .installer_here()
        .with_processes(|| desktop_at((2, 1, 110)));
    let review = installer.preview(ReviewAction::Connect).unwrap();
    assert_eq!(
        review.planned_for,
        Some(super::PlannedFor {
            version: "2.1.110".to_owned(),
            source: "Claude Desktop".to_owned(),
        })
    );
    let text = side(&review.files[1], LineChange::Removed).join("\n");
    assert!(!text.contains("PostToolUseFailure"), "{text}");
    assert!(text.contains("SubagentStart"), "{text}");
}

/// Desktop bundling an older Claude Code after Connect: the launch check takes out the hook it
/// lacks on its own, and the status says so.
#[test]
fn an_older_reader_at_launch_retires_hooks_and_says_so() {
    let home = Home::new();
    install_claude(&home, "2.1.332");
    connect(&home.installer_here());
    let installer = home
        .installer_here()
        .with_processes(|| desktop_at((2, 1, 110)));
    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::Connected, "{status:?}");
    assert_eq!(status.launch.unwrap().repaired, ["~/.claude/settings.json"]);
    assert!(!nakama_events(&home).contains(&"PostToolUseFailure".to_owned()));
    let notices = status.notices.join(" ");
    assert!(
        notices.contains(
            "Nakama took out its PostToolUseFailure hook: Claude Code 2.1.110 (Claude Desktop) does not have it."
        ),
        "{notices}"
    );
}

/// A Claude Code older than Nakama supports: nothing installed changes, and the status names it.
#[test]
fn a_reader_too_old_is_named_and_changes_nothing() {
    let home = Home::new();
    install_claude(&home, "2.1.332");
    connect(&home.installer_here());
    let before = fs::read_to_string(home.settings()).unwrap();
    install_claude(&home, "2.0.30");
    let installer = home.installer_here();
    let status = installer.check_on_launch();
    assert_eq!(status.state, ConnectionState::Connected, "{status:?}");
    assert_eq!(fs::read_to_string(home.settings()).unwrap(), before);
    assert_eq!(status.planned_for, None);
    let notices = status.notices.join(" ");
    assert!(
        notices
            .contains("Claude Code 2.0.30 (~/.local/bin/claude) is older than Claude Code 2.1.101"),
        "{notices}"
    );
}

mod reporting {
    //! INS-9 (Q40): a connected Claude Code whose new sessions send nothing is "not reporting",
    //! with the `/doctor` hint; never right after launch or Connect, and never without Claude
    //! Code running.

    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use nakama_core::ingest::Activity;
    use nakama_core::installer::{ClaudeKind, ClaudeProcess, QUIET_AFTER};
    use nakama_schema::Timestamp;

    use std::fs;

    use super::{ConfirmOutcome, Home, Installer, ReviewAction};
    use crate::installer::{ConnectionState, ReportingState};

    const MINUTE: u64 = 60_000_000;

    /// A fake clock and process table, and the ingest server's activity, for one installer.
    struct World {
        now: Arc<AtomicU64>,
        agents: Arc<std::sync::Mutex<Vec<ClaudeProcess>>>,
        activity: Activity,
    }

    impl World {
        fn new() -> Self {
            Self {
                now: Arc::new(AtomicU64::new(1_000 * MINUTE)),
                agents: Arc::default(),
                activity: Activity::default(),
            }
        }

        fn installer(&self, home: &Home) -> Installer {
            let now = Arc::clone(&self.now);
            let agents = Arc::clone(&self.agents);
            home.installer_here()
                .with_clock(move || Timestamp::from_micros(now.load(Ordering::Relaxed)))
                .with_processes(move || agents.lock().unwrap().clone())
                .with_activity(self.activity.clone())
        }

        fn now(&self) -> Timestamp {
            Timestamp::from_micros(self.now.load(Ordering::Relaxed))
        }

        fn wait(&self, minutes: u64) {
            self.now.fetch_add(minutes * MINUTE, Ordering::Relaxed);
        }

        /// A Claude Code session starts now, in a terminal or in Claude Desktop.
        fn start(&self, kind: ClaudeKind) {
            self.agents.lock().unwrap().push(ClaudeProcess {
                pid: 4_242,
                kind,
                version: None,
                started: Some(self.now()),
                terminal: kind == ClaudeKind::Terminal,
                from_shell: kind == ClaudeKind::Terminal,
            });
        }

        /// Its `SessionStart` arrives now.
        fn batch(&self) {
            self.activity.record(self.now());
        }
    }

    fn connected(world: &World, home: &Home) -> Installer {
        let installer = world.installer(home);
        let review = installer.preview(ReviewAction::Connect).unwrap();
        assert!(matches!(
            installer.confirm(&review.id).unwrap(),
            ConfirmOutcome::Applied { .. }
        ));
        installer
    }

    #[test]
    fn a_session_that_sends_nothing_is_not_reporting_with_the_doctor_hint() {
        for kind in [ClaudeKind::Terminal, ClaudeKind::Desktop] {
            let home = Home::new();
            let world = World::new();
            let installer = connected(&world, &home);
            world.wait(1);
            world.start(kind);
            world.wait(QUIET_AFTER.as_secs() / 60 + 1);
            let status = installer.status();
            // The files are fine: the state stays connected; reporting says what is wrong.
            assert_eq!(status.state, ConnectionState::Connected);
            assert_eq!(
                status.reporting.state,
                ReportingState::NotReporting,
                "{kind:?}"
            );
            let message = status.reporting.message.unwrap();
            assert_eq!(
                message,
                "Claude Code is running, but Nakama has heard nothing from its new sessions for 3 \
                 minutes. If they should be reporting, Claude Code may be ignoring its hooks: an \
                 invalid value in its settings, or disableAllHooks in a project’s \
                 .claude/settings.json or .claude/settings.local.json, turns them off. Run \
                 /doctor in Claude Code to check."
            );
        }
    }

    #[test]
    fn each_status_check_tells_ingest_whether_prompts_are_reminded() {
        // HKH-9: the server answers a prompt with no reminder only while this is on.
        let home = Home::new();
        let world = World::new();
        let reminders = nakama_core::answered::Reminders::default();
        let installer = world.installer(&home).with_reminders(reminders.clone());
        let _ = installer.status();
        assert!(!reminders.on(), "not connected");
        let review = installer.preview(ReviewAction::Connect).unwrap();
        assert!(matches!(
            installer.confirm(&review.id).unwrap(),
            ConfirmOutcome::Applied { .. }
        ));
        let _ = installer.status();
        assert!(reminders.on(), "connected");
    }

    #[test]
    fn a_session_that_reported_is_reporting() {
        let home = Home::new();
        let world = World::new();
        let installer = connected(&world, &home);
        world.wait(1);
        world.start(ClaudeKind::Terminal);
        world.batch();
        world.wait(30);
        let status = installer.status();
        assert_eq!(status.reporting.state, ReportingState::Reporting);
        assert_eq!(status.reporting.message, None);
    }

    #[test]
    fn no_claude_code_running_is_not_checked() {
        let home = Home::new();
        let world = World::new();
        let installer = connected(&world, &home);
        world.wait(600);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotChecked
        );
    }

    /// Sessions that started before the app (or before Connect) sent their `SessionStart` to
    /// nobody: their silence is not judged, so a launch never starts with a false alarm.
    #[test]
    fn no_false_alarm_right_after_launch_or_connect() {
        let home = Home::new();
        let world = World::new();
        world.start(ClaudeKind::Terminal);
        world.wait(60);
        let installer = connected(&world, &home);
        world.wait(60);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotChecked
        );

        // The next launch: the old session is still silent, and a new one has not had time.
        let relaunched = world.installer(&home);
        assert_eq!(
            relaunched.check_on_launch().reporting.state,
            ReportingState::NotChecked
        );
        world.start(ClaudeKind::Desktop);
        world.wait(1);
        assert_eq!(
            relaunched.status().reporting.state,
            ReportingState::NotChecked
        );
    }

    /// A session that started while Nakama was not connected sent its `SessionStart` to nobody:
    /// after Connect it is not judged, however long it stays silent.
    #[test]
    fn no_false_alarm_for_a_session_started_before_connect() {
        let home = Home::new();
        let world = World::new();
        let installer = world.installer(&home);
        world.wait(10);
        world.start(ClaudeKind::Terminal);
        world.wait(1);
        let review = installer.preview(ReviewAction::Connect).unwrap();
        assert!(matches!(
            installer.confirm(&review.id).unwrap(),
            ConfirmOutcome::Applied { .. }
        ));
        world.wait(3);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotChecked
        );
        // A session that starts after Connect is judged.
        world.start(ClaudeKind::Terminal);
        world.wait(3);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotReporting
        );
    }

    /// The same after a launch repair rewrote the hooks.
    #[test]
    fn no_false_alarm_for_a_session_started_before_a_launch_repair() {
        let home = Home::new();
        let world = World::new();
        let installer = connected(&world, &home);
        world.wait(5);
        world.start(ClaudeKind::Terminal);
        // The hooks need a repair (they point at another home's guard).
        let settings = home.settings();
        let guard = home.home.join(".nakama/bin/nakama-hook");
        let text = fs::read_to_string(&settings).unwrap().replace(
            &guard.to_string_lossy().into_owned(),
            "/Users/old/.nakama/bin/nakama-hook",
        );
        fs::write(&settings, text).unwrap();
        world.wait(1);
        let status = installer.check_on_launch();
        assert_eq!(status.launch.unwrap().repaired, ["~/.claude/settings.json"]);
        world.wait(5);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotChecked
        );
    }

    /// Without the ingest server nothing can arrive: whether sessions report is not checked.
    #[test]
    fn without_the_ingest_server_it_is_not_checked() {
        let home = Home::new();
        let now = Arc::new(AtomicU64::new(1_000 * MINUTE));
        let clock = Arc::clone(&now);
        let installer = home
            .installer_here()
            .with_clock(move || Timestamp::from_micros(clock.load(Ordering::Relaxed)))
            .with_processes(move || {
                vec![ClaudeProcess {
                    pid: 1,
                    kind: ClaudeKind::Desktop,
                    version: None,
                    started: Some(Timestamp::from_micros(1_001 * MINUTE)),
                    terminal: false,
                    from_shell: false,
                }]
            });
        let review = installer.preview(ReviewAction::Connect).unwrap();
        installer.confirm(&review.id).unwrap();
        now.fetch_add(30 * MINUTE, Ordering::Relaxed);
        assert_eq!(
            installer.status().reporting.state,
            ReportingState::NotChecked
        );
    }

    /// A server that started and then failed hears nothing more: that is not every new session
    /// failing to report, so it is not checked from then on, and the watch says so once.
    #[test]
    fn a_stopped_ingest_server_is_not_checked() {
        let home = Home::new();
        let world = World::new();
        let installer = connected(&world, &home);
        world.wait(1);
        world.start(ClaudeKind::Terminal);
        world.wait(5);
        assert_eq!(
            installer.reporting_changed().map(|s| s.reporting.state),
            Some(ReportingState::NotReporting)
        );
        world.activity.stop();
        assert_eq!(
            installer.reporting_changed().map(|s| s.reporting.state),
            Some(ReportingState::NotChecked)
        );
        world.start(ClaudeKind::Desktop);
        world.wait(30);
        let status = installer.status();
        assert_eq!(status.state, ConnectionState::Connected);
        assert_eq!(status.reporting.state, ReportingState::NotChecked);
        assert!(installer.reporting_changed().is_none());
    }

    #[test]
    fn not_connected_is_not_checked() {
        let home = Home::new();
        let world = World::new();
        let installer = world.installer(&home);
        world.wait(1);
        world.start(ClaudeKind::Terminal);
        world.wait(30);
        let status = installer.status();
        assert_eq!(status.state, ConnectionState::NotConnected);
        assert_eq!(status.reporting.state, ReportingState::NotChecked);
    }

    /// The watch announces a change of state once, not every tick, and not the growing minutes.
    #[test]
    fn the_watch_announces_changes_only() {
        let home = Home::new();
        let world = World::new();
        let installer = connected(&world, &home);
        assert!(installer.reporting_changed().is_none());
        world.wait(1);
        world.start(ClaudeKind::Terminal);
        world.wait(5);
        let status = installer.reporting_changed().expect("now not reporting");
        assert_eq!(status.reporting.state, ReportingState::NotReporting);
        world.wait(5);
        assert!(installer.reporting_changed().is_none());
        // The user fixes the settings (Claude Code reads them live), and a new session reports.
        world.start(ClaudeKind::Terminal);
        world.batch();
        world.wait(1);
        let status = installer.reporting_changed().expect("reporting again");
        assert_eq!(status.reporting.state, ReportingState::Reporting);
    }
}
