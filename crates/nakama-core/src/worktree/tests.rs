//! Worktree resolution against folders laid out as git lays them out, in temporary directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use super::{LinkedWorktree, Worktrees, linked_worktree};

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A main worktree at `<root>/repos/app`, with a `.git` directory.
fn main_repo(root: &Path) -> PathBuf {
    let main = root.join("repos/app");
    write(&main.join(".git/HEAD"), "ref: refs/heads/main\n");
    main
}

/// Registers a linked worktree of `main` named `name` at `folder`, as `git worktree add` does,
/// writing `link` as the `.git` file's `gitdir:` path.
fn add_worktree(main: &Path, name: &str, folder: &Path, link: &str, head: &str) {
    let git_dir = main.join(".git/worktrees").join(name);
    write(&git_dir.join("commondir"), "../..\n");
    write(&git_dir.join("HEAD"), head);
    write(
        &git_dir.join("gitdir"),
        &format!("{}\n", folder.join(".git").display()),
    );
    write(&folder.join(".git"), &format!("gitdir: {link}\n"));
}

#[test]
fn a_sibling_worktree_belongs_to_the_main_worktree() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = root.path().join("repos/app-feature");
    let git_dir = main.join(".git/worktrees/app-feature");
    add_worktree(
        &main,
        "app-feature",
        &folder,
        &git_dir.display().to_string(),
        "ref: refs/heads/feature/login\n",
    );

    let worktree = linked_worktree(&folder).expect("a linked worktree");
    assert_eq!(worktree.main, main);
    assert_eq!(worktree.branch.as_deref(), Some("feature/login"));
}

#[test]
fn a_claude_code_worktree_belongs_to_its_repository() {
    // Claude Code puts its worktrees under `<repo>/.claude/worktrees/<name>`. The `.git` file may
    // hold a relative path (`worktree.useRelativePaths`), and HEAD may be detached.
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = main.join(".claude/worktrees/x");
    add_worktree(
        &main,
        "x",
        &folder,
        "../../../.git/worktrees/x",
        "0123456789abcdef0123456789abcdef01234567\n",
    );

    let worktree = linked_worktree(&folder).expect("a linked worktree");
    assert_eq!(worktree.main, main);
    assert_eq!(worktree.branch, None, "a detached HEAD has no branch");
}

#[test]
fn a_submodule_is_its_own_project() {
    // A submodule's `.git` file points into `.git/modules/`, which has no `commondir`.
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = main.join("libs/lib");
    write(
        &main.join(".git/modules/lib/HEAD"),
        "ref: refs/heads/main\n",
    );
    write(&folder.join(".git"), "gitdir: ../../.git/modules/lib\n");

    assert_eq!(linked_worktree(&folder), None);
}

#[test]
fn plain_folders_and_main_worktrees_are_their_own_project() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let plain = root.path().join("notes");
    fs::create_dir_all(&plain).unwrap();

    assert_eq!(linked_worktree(&plain), None);
    assert_eq!(linked_worktree(&main), None);
    assert_eq!(linked_worktree(&root.path().join("missing")), None);
}

#[test]
fn a_broken_git_file_falls_back_to_the_folder() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = root.path().join("repos/app-broken");
    let cases: [(&str, Option<&str>); 7] = [
        ("", None),
        ("not a gitdir line\n", None),
        ("gitdir:   \n", None),
        // The git directory is gone (a worktree removed by hand).
        ("gitdir: ../app/.git/worktrees/gone\n", None),
        // The git directory exists but its commondir is empty.
        ("gitdir: ../app/.git/worktrees/empty\n", Some("")),
        // The commondir points nowhere.
        (
            "gitdir: ../app/.git/worktrees/dangling\n",
            Some("../../../nowhere/.git"),
        ),
        // A path that names nothing.
        ("gitdir: \u{fffd}\n", None),
    ];
    for (dot_git, commondir) in cases {
        let name = dot_git
            .trim()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        if let Some(commondir) = commondir {
            write(
                &main.join(".git/worktrees").join(&name).join("commondir"),
                commondir,
            );
        }
        write(&folder.join(".git"), dot_git);
        assert_eq!(linked_worktree(&folder), None, "{dot_git:?}");
    }
    fs::write(folder.join(".git"), [0xff, 0xfe, b'\n']).unwrap();
    assert_eq!(linked_worktree(&folder), None, "invalid UTF-8");
}

#[test]
fn a_bare_repositorys_worktrees_are_their_own_project() {
    // `git clone --bare app.git` then `git worktree add`: the common directory is not a `.git`
    // directory, so there is no main worktree to group under.
    let root = TempDir::new().unwrap();
    let bare = root.path().join("repos/app.git");
    let folder = root.path().join("repos/app-feature");
    write(&bare.join("HEAD"), "ref: refs/heads/main\n");
    write(&bare.join("worktrees/app-feature/commondir"), "../..\n");
    write(
        &bare.join("worktrees/app-feature/HEAD"),
        "ref: refs/heads/feature\n",
    );
    write(
        &folder.join(".git"),
        &format!("gitdir: {}\n", bare.join("worktrees/app-feature").display()),
    );

    assert_eq!(linked_worktree(&folder), None);
}

#[test]
fn the_cache_resolves_once_and_refresh_rereads_the_branch() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = root.path().join("repos/app-feature");
    let git_dir = main.join(".git/worktrees/app-feature");
    add_worktree(
        &main,
        "app-feature",
        &folder,
        &git_dir.display().to_string(),
        "ref: refs/heads/one\n",
    );
    let worktrees = Worktrees::default();
    let first = worktrees.get(&folder).expect("a linked worktree");
    assert_eq!(first.branch.as_deref(), Some("one"));

    // The worktree switches branch, then its `.git` file disappears: `get` keeps the cached
    // answer, `refresh` reads only the branch again.
    write(&git_dir.join("HEAD"), "ref: refs/heads/two\n");
    fs::remove_file(folder.join(".git")).unwrap();
    assert_eq!(worktrees.get(&folder), Some(first));
    let refreshed: Option<LinkedWorktree> = worktrees.refresh(&folder);
    assert_eq!(refreshed.as_ref().map(|w| w.main.clone()), Some(main));
    assert_eq!(
        refreshed.and_then(|worktree| worktree.branch).as_deref(),
        Some("two")
    );

    // A folder first seen as plain stays plain until the app restarts.
    let plain = root.path().join("notes");
    assert_eq!(worktrees.refresh(&plain), None);
    assert_eq!(worktrees.get(&plain), None);
}

/// Runs `git` isolated from the user's configuration.
fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("HOME", dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The files real `git` writes match what the resolver reads. Skipped where `git` is missing.
#[test]
fn worktrees_made_by_git_resolve() {
    let root = TempDir::new().unwrap();
    let main = root.path().join("repos/app");
    fs::create_dir_all(&main).unwrap();
    if !git(&main, &["init", "-q", "-b", "main"]) {
        eprintln!("git is not available; skipping");
        return;
    }
    assert!(git(&main, &["commit", "-q", "--allow-empty", "-m", "init"]));
    assert!(git(
        &main,
        &["worktree", "add", "-q", "-b", "feature", "../app-feature"]
    ));
    assert!(git(
        &main,
        &["worktree", "add", "-q", "--detach", ".claude/worktrees/x"]
    ));

    let sibling = linked_worktree(&root.path().join("repos/app-feature")).expect("sibling");
    assert_eq!(
        fs::canonicalize(&sibling.main).unwrap(),
        fs::canonicalize(&main).unwrap()
    );
    assert_eq!(sibling.branch.as_deref(), Some("feature"));

    let nested = linked_worktree(&main.join(".claude/worktrees/x")).expect("nested");
    assert_eq!(
        fs::canonicalize(&nested.main).unwrap(),
        fs::canonicalize(&main).unwrap()
    );
    assert_eq!(nested.branch, None);

    assert_eq!(linked_worktree(&main), None);
}
