//! Tests for the installer commands (INS-3). Each runs in its own temporary home: Claude Code's
//! config directory, `~/.nakama` and the support directory are all inside it, so no test reads or
//! writes the real `~/.claude*` or `~/.nakama`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nakama_core::installer::Paths;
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
        let helper = PathBuf::from("/Applications/Nakama.app/Contents/MacOS/nakama");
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

fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .lines()
        .map(str::to_owned)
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

/// Every file `review` lists holds exactly its previewed lines, each backup the file as it was,
/// and no other file changed but the install markers.
fn assert_wrote_exactly_the_preview(
    home: &Home,
    name: &str,
    original: &BTreeMap<PathBuf, Vec<u8>>,
    review: &Review,
) {
    let connected = home.files();
    let mut expected: Vec<PathBuf> = Vec::new();
    for file in &review.files {
        let path = home.path(&file.path);
        let before = original.get(&path).map(|b| lines(b)).unwrap_or_default();
        let after = connected.get(&path).map(|b| lines(b)).unwrap_or_default();
        assert_eq!(
            side(file, LineChange::Added),
            before,
            "{name}: {}",
            file.path
        );
        assert_eq!(
            side(file, LineChange::Removed),
            after,
            "{name}: {}",
            file.path
        );
        expected.push(path);
        if let Some(backup) = &file.backup {
            assert_eq!(
                connected.get(&home.path(backup)),
                original.get(&home.path(&file.path))
            );
            expected.push(home.path(backup));
        }
    }
    let markers = home.markers();
    let changed: Vec<&PathBuf> = connected
        .keys()
        .chain(original.keys())
        .filter(|p| original.get(*p) != connected.get(*p))
        .filter(|p| !p.starts_with(&markers))
        .collect();
    for path in &changed {
        assert!(
            expected.contains(path),
            "{name}: {} changed but was not previewed",
            path.display()
        );
    }
}

/// PRD 05 AC-8, AC-9 and FR-1 for the hooks target: Connect writes exactly the files the preview
/// showed, each with exactly the previewed lines, and touches nothing else but backups and
/// markers; Disconnect then gives every original file back byte for byte.
#[test]
fn connect_writes_exactly_the_preview_and_disconnect_restores_every_byte() {
    for name in [
        "user-hooks.json",
        "real-shape.json",
        "tabs-crlf.json",
        "empty-object.json",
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
        assert_eq!(
            applied(installer.confirm(&review.id).unwrap()),
            ConnectionState::Connected
        );

        assert_wrote_exactly_the_preview(&home, name, &original, &review);
        let markers = home.markers();

        let review = installer.preview(ReviewAction::Disconnect).unwrap();
        assert!(review.files.iter().all(|f| f.removed > 0), "{name}");
        assert_eq!(
            applied(installer.confirm(&review.id).unwrap()),
            ConnectionState::NotConnected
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
