//! Ignore list matching (PRD 03 FR-18) and its file.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::*;
use crate::launcher::LauncherKind;

const HOME: &str = "/Users/me";

fn list(folders: &[&str], launchers: &[&str]) -> IgnoreList {
    IgnoreList {
        folders: folders.iter().map(|&entry| entry.to_owned()).collect(),
        launchers: launchers.iter().map(|&entry| entry.to_owned()).collect(),
    }
}

/// A matcher that resolves no symlinks, with case as given.
fn folders(folders: &[&str], ignore_case: bool) -> Matcher {
    Matcher::with(
        &list(folders, &[]),
        Some(Path::new(HOME)),
        ignore_case,
        |_| None,
    )
    .expect("a valid list")
}

fn app(name: &str) -> Launcher {
    Launcher {
        kind: LauncherKind::Other,
        name: name.to_owned(),
    }
}

#[test]
fn an_empty_list_hides_nothing() {
    let matcher = Matcher::default();
    assert!(matcher.is_empty());
    assert!(!matcher.hides(["/"], Some(&app("Anything"))));
}

#[test]
fn folders_match_by_whole_components() {
    let matcher = folders(&["/work/agents"], false);
    assert!(matcher.hides_folder("/work/agents"));
    assert!(matcher.hides_folder("/work/agents/one"));
    assert!(matcher.hides_folder("/work/agents/one/two/"));
    assert!(!matcher.hides_folder("/work/agents-old"));
    assert!(!matcher.hides_folder("/work/agent"));
    assert!(!matcher.hides_folder("/work"));
    assert!(!matcher.hides_folder("/other/work/agents"));
}

#[test]
fn trailing_slashes_dots_and_repeated_slashes_make_no_difference() {
    for entry in [
        "/work/agents/",
        "/work//agents",
        "/work/./agents",
        "/work/x/../agents",
    ] {
        let matcher = folders(&[entry], false);
        assert!(matcher.hides_folder("/work/agents/one"), "{entry}");
        assert!(matcher.hides_folder("/work//agents/./one/"), "{entry}");
        assert!(!matcher.hides_folder("/work/agentsx"), "{entry}");
    }
}

#[test]
fn tilde_is_the_home_directory() {
    let matcher = folders(&["~/Library/Application Support/Agent App/agent/"], false);
    assert!(matcher.hides_folder("/Users/me/Library/Application Support/Agent App/agent/task-1"));
    assert!(!matcher.hides_folder("/Users/me/Library/Application Support/Agent App"));
    assert!(!matcher.hides_folder("/Users/other/Library/Application Support/Agent App/agent/x"));
}

#[test]
fn entries_that_would_ignore_everything_are_refused() {
    for entry in [
        "/",
        "/..",
        "//",
        "/a/..",
        "~",
        "~/",
        "~/..",
        "/Users",
        "/Users/",
        "/Users/me",
        "/Users/me/x/..",
    ] {
        let result = Matcher::with(&list(&[entry], &[]), Some(Path::new(HOME)), false, |_| None);
        assert!(
            matches!(result, Err(IgnoreError::TooBroad(_))),
            "{entry}: {result:?}"
        );
    }
    // Through a symlink to the root.
    let result = Matcher::with(&list(&["/link"], &[]), None, false, |_| {
        Some(PathBuf::from("/"))
    });
    assert!(matches!(result, Err(IgnoreError::TooBroad(_))));
    // A folder inside the home folder is fine, and so is another user's.
    assert!(folders(&["~/x"], false).hides_folder("/Users/me/x/y"));
    assert!(folders(&["/Users/other"], false).hides_folder("/Users/other/y"));
    // Without a known home, only the root is too broad.
    assert!(Matcher::with(&list(&["/Users"], &[]), None, false, |_| None).is_ok());
}

#[test]
fn a_lenient_match_leaves_out_only_the_invalid_entries() {
    let (matcher, kept, invalid) = Matcher::lenient(
        &list(&["/a", "relative", "/", "/b"], &["App"]),
        Some(Path::new(HOME)),
    );
    assert_eq!(kept, list(&["/a", "/b"], &["App"]));
    assert_eq!(invalid.len(), 2);
    assert!(matcher.hides_folder("/a/x") && matcher.hides_folder("/b/x"));
    assert!(!matcher.hides_folder("/c"));
}

#[test]
fn relative_entries_and_an_unknown_home_are_rejected() {
    for entry in ["work/agents", "./agents", "~other/agents", ""] {
        let result = Matcher::with(
            &list(&[entry, "x"], &[]),
            Some(Path::new(HOME)),
            false,
            |_| None,
        );
        assert!(
            matches!(result, Err(IgnoreError::NotAbsolute(_))),
            "{entry}"
        );
    }
    let result = Matcher::with(&list(&["~/agents"], &[]), None, false, |_| None);
    assert!(matches!(result, Err(IgnoreError::NoHome(_))));
}

#[test]
fn blank_entries_and_repeats_are_dropped() {
    let tidied = list(&[" /a ", "", "/a", "  ", "/b"], &["X", " X", ""]).tidied();
    assert_eq!(tidied, list(&["/a", "/b"], &["X"]));
}

#[test]
fn relative_and_blank_session_folders_never_match() {
    let matcher = folders(&["/a"], false);
    assert!(matcher.hides_folder("/a/anything"));
    assert!(!matcher.hides_folder(""));
    assert!(!matcher.hides_folder("relative/path"));
}

#[test]
fn case_is_ignored_only_where_volumes_ignore_it() {
    let insensitive = folders(&["~/Library/Agent App/"], true);
    assert!(insensitive.hides_folder("/users/ME/library/agent app/run"));
    let sensitive = folders(&["~/Library/Agent App/"], false);
    assert!(sensitive.hides_folder("/Users/me/Library/Agent App/run"));
    assert!(!sensitive.hides_folder("/Users/me/library/agent app/run"));
}

#[test]
fn symlinks_in_an_entry_match_both_ways() {
    // The entry is written through a link; the session reports the real folder, or the link.
    let resolve = |path: &Path| {
        path.strip_prefix("/tmp")
            .ok()
            .map(|rest| Path::new("/private/tmp").join(rest))
    };
    let matcher = Matcher::with(&list(&["/tmp/agents"], &[]), None, false, resolve).unwrap();
    assert!(matcher.hides_folder("/private/tmp/agents/one"));
    assert!(matcher.hides_folder("/tmp/agents/one"));
    assert!(!matcher.hides_folder("/private/tmp/other"));
}

#[test]
fn symlinks_resolve_on_the_disk_as_far_as_the_path_exists() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let entry = link.join("not-yet").to_string_lossy().into_owned();

    let matcher = Matcher::new(&list(&[&entry], &[]), None).unwrap();
    let real = real.canonicalize().unwrap();
    assert!(matcher.hides_folder(&real.join("not-yet/run").to_string_lossy()));
    assert!(matcher.hides_folder(&format!("{entry}/run")));
    assert!(!matcher.hides_folder(&real.join("other").to_string_lossy()));
}

#[test]
fn launchers_match_by_name_ignoring_case() {
    let matcher = Matcher::with(&list(&[], &["agent app"]), None, false, |_| None).unwrap();
    assert!(matcher.hides(Vec::<&str>::new(), Some(&app("Agent App"))));
    assert!(!matcher.hides(Vec::<&str>::new(), Some(&app("Agent App 2"))));
    assert!(!matcher.hides(["/work"], None));
}

#[test]
fn any_of_the_session_folders_matches() {
    let matcher = folders(&["/repos/main"], false);
    // A linked worktree elsewhere, grouped under its repository's main worktree.
    assert!(matcher.hides(["/worktrees/feature", "/repos/main"], None));
    assert!(!matcher.hides(["/worktrees/feature"], None));
}

fn temp_file() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("support").join(IGNORE_FILE);
    (dir, path)
}

#[test]
fn nothing_is_ignored_by_default() {
    let (_dir, path) = temp_file();
    let ignore = Ignore::load(path.clone(), Some(PathBuf::from(HOME)));
    assert_eq!(ignore.list(), IgnoreList::default());
    assert!(ignore.matcher().is_empty());
    assert!(
        !path.exists(),
        "nothing is written until the user adds something"
    );
}

#[test]
fn a_set_list_takes_effect_at_once_and_is_saved() {
    let (_dir, path) = temp_file();
    let ignore = Ignore::load(path.clone(), Some(PathBuf::from(HOME)));
    let before = ignore.matcher();

    let saved = ignore
        .set(&list(&["~/agents/ ", "~/agents/"], &["Agent App"]))
        .unwrap();
    assert_eq!(saved, list(&["~/agents/"], &["Agent App"]));
    assert!(ignore.matcher().hides_folder("/Users/me/agents/run"));
    assert!(
        !before.hides_folder("/Users/me/agents/run"),
        "a matcher already taken is unchanged"
    );

    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let reloaded = Ignore::load(path, Some(PathBuf::from(HOME)));
    assert_eq!(reloaded.list(), saved);
    assert!(reloaded.matcher().hides_folder("/Users/me/agents/run"));

    ignore.set(&IgnoreList::default()).unwrap();
    assert!(ignore.matcher().is_empty());
}

#[test]
fn an_invalid_list_changes_nothing() {
    let (_dir, path) = temp_file();
    let ignore = Ignore::load(path.clone(), Some(PathBuf::from(HOME)));
    ignore.set(&list(&["/a"], &[])).unwrap();
    let error = ignore.set(&list(&["/b", "relative"], &[])).unwrap_err();
    assert!(matches!(error, IgnoreError::NotAbsolute(entry) if entry == "relative"));
    assert_eq!(ignore.list(), list(&["/a"], &[]));
    assert_eq!(Ignore::load(path, None).list(), list(&["/a"], &[]));
}

#[test]
fn a_file_that_is_not_a_list_is_moved_aside_not_overwritten() {
    let (_dir, path) = temp_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{not json").unwrap();
    let ignore = Ignore::load(path.clone(), None);
    assert!(ignore.matcher().is_empty());
    let aside = path.with_file_name("ignore.json.invalid");
    assert_eq!(std::fs::read(&aside).unwrap(), b"{not json");
    ignore.set(&list(&["/a"], &[])).unwrap();
    assert_eq!(Ignore::load(path, None).list(), list(&["/a"], &[]));
    assert_eq!(
        std::fs::read(&aside).unwrap(),
        b"{not json",
        "the user's text is kept"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_never_overwritten() {
    let (_dir, path) = temp_file();
    // A folder where the file should be: reading it fails, and so would a careless save.
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("keep"), b"x").unwrap();
    let ignore = Ignore::load(path.clone(), None);
    assert!(ignore.matcher().is_empty());
    let error = ignore.set(&list(&["/a"], &[])).unwrap_err();
    assert!(matches!(error, IgnoreError::Io(_)), "{error}");
    assert!(ignore.matcher().is_empty());
    assert!(path.join("keep").exists());
}

#[test]
fn one_invalid_entry_in_the_file_leaves_the_others_in_effect() {
    let (_dir, path) = temp_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        br#"{"folders": ["/a", "relative", "/"], "launchers": ["App"]}"#,
    )
    .unwrap();
    let ignore = Ignore::load(path, None);
    assert_eq!(ignore.list(), list(&["/a"], &["App"]));
    assert!(ignore.matcher().hides_folder("/a/b"));
}

#[test]
fn concurrent_changes_never_interleave() {
    let (_dir, path) = temp_file();
    let ignore = std::sync::Arc::new(Ignore::load(path.clone(), None));
    let threads: Vec<_> = (0..8)
        .map(|thread| {
            let ignore = std::sync::Arc::clone(&ignore);
            std::thread::spawn(move || {
                for round in 0..25 {
                    ignore
                        .set(&list(&[&format!("/t{thread}/r{round}")], &[]))
                        .unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    // The file and the list in effect are the same, whole list.
    let saved = Ignore::load(path, None).list();
    assert_eq!(saved, ignore.list());
    assert_eq!(saved.folders.len(), 1);
}

#[test]
fn the_file_is_readable_json_the_user_can_edit() {
    let (_dir, path) = temp_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, br#"{"folders": ["/a/"]}"#).unwrap();
    let ignore = Ignore::load(path, None);
    assert_eq!(ignore.list(), list(&["/a/"], &[]));
    assert!(ignore.matcher().hides_folder("/a/b"));
}
