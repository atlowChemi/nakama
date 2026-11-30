//! Worktree resolution against folders laid out as git lays them out, in temporary directories.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::{
    Bounds, LinkedWorktree, Memory, RESOLVER_THREADS, Resolution, Saved, Unreadable, Worktrees,
    group_key, linked_worktree, resolve_folder, resolve_folder_within,
};
use crate::store::FolderMemory;

/// Long enough for the resolver thread on a loaded machine; tests only wait this long on failure.
const WAIT: Duration = Duration::from_secs(10);

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A git directory at `<folder>/.git`, as git takes one: `HEAD`, `objects` and `refs`.
fn git_directory(folder: &Path) {
    write(&folder.join(".git/HEAD"), "ref: refs/heads/main\n");
    fs::create_dir_all(folder.join(".git/objects")).unwrap();
    fs::create_dir_all(folder.join(".git/refs/heads")).unwrap();
}

/// A main worktree at `<root>/repos/app`, with a `.git` directory.
fn main_repo(root: &Path) -> PathBuf {
    let main = root.join("repos/app");
    git_directory(&main);
    main
}

/// Registers a linked worktree of `main` named `name` at `folder`, as `git worktree add` does,
/// writing `link` as the `.git` file's `gitdir:` path. Returns its git directory.
fn add_worktree(main: &Path, name: &str, folder: &Path, link: &str, head: &str) -> PathBuf {
    let git_dir = main.join(".git/worktrees").join(name);
    write(&git_dir.join("commondir"), "../..\n");
    write(&git_dir.join("HEAD"), head);
    write(
        &git_dir.join("gitdir"),
        &format!("{}\n", folder.join(".git").display()),
    );
    write(&folder.join(".git"), &format!("gitdir: {link}\n"));
    git_dir
}

/// A sibling worktree `<root>/repos/app-feature` of `<root>/repos/app` on `branch`, with an
/// absolute `gitdir`. Returns (main, worktree folder, its git directory).
fn sibling(root: &Path, branch: &str) -> (PathBuf, PathBuf, PathBuf) {
    let main = main_repo(root);
    let folder = root.join("repos/app-feature");
    let git_dir = main.join(".git/worktrees/app-feature");
    add_worktree(
        &main,
        "app-feature",
        &folder,
        &git_dir.display().to_string(),
        &format!("ref: refs/heads/{branch}\n"),
    );
    (main, folder, git_dir)
}

/// Replaces `path` whole, as git does (write elsewhere, then rename), so a reader never sees it
/// half written.
fn replace(path: &Path, text: &str) {
    let staged = path.with_extension("lock");
    fs::write(&staged, text).unwrap();
    fs::rename(&staged, path).unwrap();
}

fn mkfifo(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

/// Runs `linked_worktree` on another thread and fails if it does not return within [`WAIT`].
fn within_wait(folder: &Path) -> Result<Option<LinkedWorktree>, Unreadable> {
    let (sender, receiver) = mpsc::channel();
    let folder = folder.to_path_buf();
    std::thread::spawn(move || sender.send(linked_worktree(&folder)));
    receiver.recv_timeout(WAIT).expect("resolution hung")
}

#[test]
fn a_sibling_worktree_belongs_to_the_main_worktree() {
    let root = TempDir::new().unwrap();
    let (main, folder, _) = sibling(root.path(), "feature/login");

    let worktree = linked_worktree(&folder)
        .unwrap()
        .expect("a linked worktree");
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

    let worktree = linked_worktree(&folder)
        .unwrap()
        .expect("a linked worktree");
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

    assert_eq!(linked_worktree(&folder), Ok(None));
}

#[test]
fn plain_folders_main_worktrees_and_relative_paths_are_their_own_project() {
    let root = TempDir::new().unwrap();
    let (main, _, _) = sibling(root.path(), "feature");
    let plain = root.path().join("notes");
    fs::create_dir_all(&plain).unwrap();

    assert_eq!(linked_worktree(&plain), Ok(None));
    assert_eq!(linked_worktree(&main), Ok(None));
    assert_eq!(linked_worktree(&root.path().join("missing")), Ok(None));
}

/// Set for [`relative_folder_probe`]: the relative path of a worktree from its working directory.
const RELATIVE_PROBE: &str = "NAKAMA_TEST_RELATIVE_WORKTREE";

#[test]
fn a_relative_folder_is_never_looked_up_in_the_apps_own_directory() {
    // A real worktree in the system's temporary directory, reachable by a relative path from the
    // working directory of a child run of this test binary: without the absolute-path check it
    // would resolve there.
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = root.path().join("repos/app-feature");
    add_worktree(
        &main,
        "app-feature",
        &folder,
        "../app/.git/worktrees/app-feature",
        "ref: refs/heads/feature\n",
    );
    assert!(
        linked_worktree(&folder).unwrap().is_some(),
        "absolute: a worktree"
    );

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "worktree::tests::relative_folder_probe",
            "--ignored",
            "--test-threads=1",
        ])
        .current_dir(root.path())
        .env(RELATIVE_PROBE, "repos/app-feature")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(
        stdout.contains("1 passed"),
        "the probe did not run: {stdout}"
    );
}

/// Run by [`a_relative_folder_is_never_looked_up_in_the_apps_own_directory`] in a child process.
#[test]
#[ignore = "run in a child process by a_relative_folder_is_never_looked_up_in_the_apps_own_directory"]
fn relative_folder_probe() {
    let Ok(relative) = std::env::var(RELATIVE_PROBE) else {
        return;
    };
    let relative = Path::new(&relative);
    assert!(
        relative.is_relative() && relative.join(".git").is_file(),
        "the worktree is reachable from the working directory"
    );
    assert_eq!(linked_worktree(relative), Ok(None));
    let resolution = resolve_folder(relative).unwrap();
    assert_eq!(
        resolution.key, relative,
        "not resolved against the working directory"
    );
    assert_eq!(resolution.worktree, None);
}

#[test]
fn a_broken_git_file_falls_back_to_the_folder() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = root.path().join("repos/app-broken");
    let cases: [(&str, Option<&str>); 6] = [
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
    ];
    for (dot_git, commondir) in cases {
        let name = dot_git.trim().rsplit('/').next().unwrap_or_default();
        if let Some(commondir) = commondir {
            write(
                &main.join(".git/worktrees").join(name).join("commondir"),
                commondir,
            );
        }
        write(&folder.join(".git"), dot_git);
        assert_eq!(linked_worktree(&folder), Ok(None), "{dot_git:?}");
    }
    fs::write(folder.join(".git"), [0xff, 0xfe, b'\n']).unwrap();
    assert_eq!(linked_worktree(&folder), Ok(None), "invalid UTF-8");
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

    assert_eq!(linked_worktree(&folder), Ok(None));
}

#[test]
fn fifos_in_place_of_git_files_never_hang() {
    // A FIFO opened for reading blocks until a writer appears; these are opened non-blocking and
    // never read, since they are not regular files.
    let root = TempDir::new().unwrap();
    let (_, folder, git_dir) = sibling(root.path(), "feature");

    fs::remove_file(git_dir.join("HEAD")).unwrap();
    mkfifo(&git_dir.join("HEAD"));
    let worktree = within_wait(&folder).unwrap().expect("still a worktree");
    assert_eq!(worktree.branch, None, "a FIFO HEAD names no branch");

    fs::remove_file(git_dir.join("commondir")).unwrap();
    mkfifo(&git_dir.join("commondir"));
    assert_eq!(within_wait(&folder), Ok(None));

    fs::remove_file(folder.join(".git")).unwrap();
    mkfifo(&folder.join(".git"));
    assert_eq!(within_wait(&folder), Ok(None));
}

#[test]
fn a_file_that_cannot_be_read_now_is_unreadable_not_no() {
    if rustix::process::geteuid().is_root() {
        eprintln!("root reads any file; skipping");
        return;
    }
    let root = TempDir::new().unwrap();
    let (_, folder, git_dir) = sibling(root.path(), "feature");
    let commondir = git_dir.join("commondir");
    fs::set_permissions(&commondir, fs::Permissions::from_mode(0o000)).unwrap();
    let result = linked_worktree(&folder);
    fs::set_permissions(&commondir, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(result, Err(Unreadable));
    assert!(
        linked_worktree(&folder).unwrap().is_some(),
        "readable again"
    );
}

#[test]
fn one_repository_through_two_paths_has_one_key() {
    // `<root>/link` is a symlink to `<root>/data`. The main worktree is reached through the link,
    // while git wrote the worktree's `gitdir` with the physical path. (On macOS the temporary
    // directory itself sits behind `/var` -> `/private/var` too.)
    let root = TempDir::new().unwrap();
    let data = root.path().join("data");
    let (_, worktree, _) = sibling(&data, "feature");
    std::os::unix::fs::symlink(&data, root.path().join("link")).unwrap();
    let main_via_link = root.path().join("link/repos/app");

    let main = resolve_folder(&main_via_link).unwrap();
    let linked = resolve_folder(&worktree).unwrap();
    assert_eq!(main.key, linked.key, "one card");
    assert_eq!(main.path, main_via_link, "shown as written");
    assert_eq!(linked.path, data.join("repos/app"), "shown as git names it");
    assert_eq!(main.worktree, None);
    assert_eq!(
        linked
            .worktree
            .as_ref()
            .map(|worktree| worktree.name.as_str()),
        Some("app-feature")
    );

    // A folder that does not exist keeps the path as written, and says so.
    let gone = root.path().join("gone/app");
    let missing = resolve_folder(&gone).unwrap();
    assert_eq!(
        (missing.key, missing.path, missing.missing),
        (gone.clone(), gone, true)
    );
    assert!(!main.missing && !linked.missing);
}

#[test]
fn a_folder_whose_symlinks_cannot_be_resolved_now_is_unreadable() {
    // A symlink loop makes `canonicalize` fail with something other than "not found": that is not
    // kept as the folder's key, it is retried.
    let root = TempDir::new().unwrap();
    std::os::unix::fs::symlink(root.path().join("b"), root.path().join("a")).unwrap();
    std::os::unix::fs::symlink(root.path().join("a"), root.path().join("b")).unwrap();
    assert_eq!(group_key(&root.path().join("a/app")), Err(Unreadable));
    assert_eq!(resolve_folder(&root.path().join("a/app")), Err(Unreadable));
}

/// A plain folder `<root>/<name>` that exists.
fn existing(root: &Path, name: &str) -> PathBuf {
    let folder = root.join(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// Receives each folder [`Worktrees`] reports as changed.
fn watched(worktrees: &Worktrees) -> mpsc::Receiver<PathBuf> {
    let (sender, receiver) = mpsc::channel();
    worktrees.on_change(move |folder| {
        let _ = sender.send(folder.to_path_buf());
    });
    receiver
}

#[test]
fn lookups_never_wait_and_the_answer_arrives_as_a_change() {
    let root = TempDir::new().unwrap();
    let (main, folder, _) = sibling(root.path(), "one");
    let worktrees = Worktrees::start();
    let changes = watched(&worktrees);

    assert_eq!(worktrees.get(&folder), None, "not resolved yet");
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    let resolution = worktrees.get(&folder).expect("resolved");
    assert_eq!(resolution.path, main);
    assert_eq!(
        resolution
            .worktree
            .and_then(|worktree| worktree.branch)
            .as_deref(),
        Some("one")
    );
}

#[test]
fn a_hung_resolution_blocks_no_caller_and_is_queued_once() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn slow(folder: &Path) -> Result<Resolution, Unreadable> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(500));
        resolve_folder(folder)
    }
    let worktrees = Worktrees::start_with(slow, Duration::from_secs(60));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let folder = existing(root.path(), "app");
    let folder = folder.as_path();

    let started = Instant::now();
    for _ in 0..100 {
        assert_eq!(worktrees.get(folder), None);
        worktrees.refresh(folder);
    }
    assert!(
        started.elapsed() < Duration::from_millis(250),
        "lookups waited"
    );
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "queued once");
}

#[test]
fn an_unreadable_folder_is_retried_without_being_asked_again() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn flaky(folder: &Path) -> Result<Resolution, Unreadable> {
        if CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(Unreadable)
        } else {
            resolve_folder(folder)
        }
    }
    let worktrees = Worktrees::start_with(flaky, Duration::from_millis(50));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let folder = existing(root.path(), "app");
    let folder = folder.as_path();

    // One lookup only, as for an idle session listed once: the retry still happens. Reported
    // first as unreadable, then with its answer.
    assert_eq!(worktrees.get(folder), None);
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    assert!(worktrees.get(folder).is_some());
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
}

#[test]
fn a_hung_folder_holds_one_thread_and_the_rest_resolve() {
    static HUNG_CALLS: AtomicUsize = AtomicUsize::new(0);
    static RELEASE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    fn hangs_on_one(folder: &Path) -> Result<Resolution, Unreadable> {
        if folder.ends_with("hung") {
            HUNG_CALLS.fetch_add(1, Ordering::SeqCst);
            while !*RELEASE.lock().unwrap() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        resolve_folder(folder)
    }
    let worktrees = Worktrees::start_with(hangs_on_one, Duration::from_secs(60));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let hung = existing(root.path(), "hung");
    let hung = hung.as_path();

    assert_eq!(worktrees.get(hung), None);
    wait_for_calls(&HUNG_CALLS, 1);
    // Asked for again while in flight: it does not take another thread.
    for _ in 0..10 {
        assert_eq!(worktrees.get(hung), None);
        worktrees.refresh(hung);
    }
    let mut expected: Vec<PathBuf> = (0..RESOLVER_THREADS * 3)
        .map(|index| existing(root.path(), &format!("app-{index}")))
        .collect();
    for folder in &expected {
        assert_eq!(worktrees.get(folder), None);
    }
    let mut resolved: Vec<PathBuf> = (0..expected.len())
        .map(|_| {
            changes
                .recv_timeout(WAIT)
                .expect("the others are not held up")
        })
        .collect();
    resolved.sort();
    expected.sort();
    assert_eq!(resolved, expected);
    assert_eq!(HUNG_CALLS.load(Ordering::SeqCst), 1, "in flight once");

    *RELEASE.lock().unwrap() = true;
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), hung);
}

#[test]
fn an_unreadable_folder_waits_for_the_retry_delay() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn failing(_: &Path) -> Result<Resolution, Unreadable> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        Err(Unreadable)
    }
    let worktrees = Worktrees::start_with(failing, Duration::from_secs(60));
    let root = TempDir::new().unwrap();
    let folder = existing(root.path(), "app");
    let folder = folder.as_path();
    assert_eq!(worktrees.get(folder), None);
    wait_for_calls(&CALLS, 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(worktrees.get(folder), None);
    worktrees.refresh(folder);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "not before the delay");
}

#[test]
fn retries_come_due_while_the_queue_is_busy() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn fails_once(folder: &Path) -> Result<Resolution, Unreadable> {
        if folder.ends_with("flaky") && CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(Unreadable);
        }
        resolve_folder(folder)
    }
    let worktrees = Worktrees::start_with(fails_once, Duration::from_millis(50));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let flaky = existing(root.path(), "flaky");
    assert_eq!(worktrees.get(&flaky), None);

    // A steady stream of new folders keeps every thread busy, never idle for a whole tick.
    // Reported twice: unreadable at first, then with the retry's answer.
    let deadline = Instant::now() + WAIT;
    let mut index = 0;
    let mut reported = 0;
    loop {
        assert!(Instant::now() < deadline, "the retry never came due");
        let busy = existing(root.path(), &format!("busy-{index}"));
        index += 1;
        assert_eq!(worktrees.get(&busy), None);
        reported += changes.try_iter().filter(|folder| *folder == flaky).count();
        if reported >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(worktrees.get(&flaky).is_some());
}

/// Makes `<root>/repos/app-feature` appear whole, as a linked worktree of `<root>/repos/app`: built
/// aside, then renamed into place, as a volume mounting would show it.
fn mount_worktree(root: &Path) {
    let staged = root.join("staged");
    let staged_main = main_repo(&staged);
    add_worktree(
        &staged_main,
        "app-feature",
        &staged.join("repos/app-feature"),
        "../app/.git/worktrees/app-feature",
        "ref: refs/heads/feature\n",
    );
    fs::rename(staged.join("repos"), root.join("repos")).unwrap();
}

#[test]
fn a_missing_folder_is_shown_as_written_and_looked_at_again_later() {
    // A folder on a volume not mounted yet: missing at first, then there, as a worktree.
    let worktrees = Worktrees::start_with(resolve_folder, Duration::from_millis(20));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let folder = root.path().join("repos/app-feature");

    assert_eq!(worktrees.get(&folder), None, "not resolved yet");
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    let waiting = worktrees.get(&folder).expect("shown as written meanwhile");
    assert_eq!(
        (waiting.key.as_path(), waiting.missing),
        (folder.as_path(), true)
    );

    mount_worktree(root.path());
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    let mounted = worktrees.get(&folder).unwrap();
    assert!(mounted.worktree.is_some() && !mounted.missing);
}

#[test]
fn a_folder_that_appears_during_its_resolution_is_not_kept_as_plain() {
    // The volume mounts while the folder is being resolved, after its absence was seen: the answer
    // says "missing", so the folder is looked at again, never kept as a plain folder.
    static ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    fn mounts_midway(folder: &Path) -> Result<Resolution, Unreadable> {
        let resolution = resolve_folder(folder);
        if let Some(root) = ROOT.lock().unwrap().take() {
            mount_worktree(&root);
        }
        resolution
    }
    let root = TempDir::new().unwrap();
    *ROOT.lock().unwrap() = Some(root.path().to_path_buf());
    let worktrees = Worktrees::start_with(mounts_midway, Duration::from_millis(20));
    let changes = watched(&worktrees);
    let folder = root.path().join("repos/app-feature");

    assert_eq!(worktrees.get(&folder), None);
    let deadline = Instant::now() + WAIT;
    loop {
        changes.recv_timeout(WAIT).expect("no further answer");
        if worktrees
            .get(&folder)
            .is_some_and(|resolution| resolution.worktree.is_some())
        {
            break;
        }
        assert!(Instant::now() < deadline, "kept as a plain folder");
    }
}

#[test]
fn relative_folders_never_touch_the_disk_through_the_resolver() {
    // `src` exists relative to the test's working directory and `nowhere/at-all` does not; both
    // are taken as written, at once and for good.
    let worktrees = Worktrees::start();
    let changes = watched(&worktrees);
    for folder in [Path::new("src"), Path::new("nowhere/at-all")] {
        assert_eq!(worktrees.get(folder), None);
        assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
        let resolution = worktrees.get(folder).expect("known");
        assert_eq!(resolution.key, folder);
        assert!(!resolution.missing && resolution.worktree.is_none());
    }
}

/// Waits until `calls` reaches `count`, for up to [`WAIT`].
fn wait_for_calls(calls: &AtomicUsize, count: usize) {
    let deadline = Instant::now() + WAIT;
    while calls.load(Ordering::SeqCst) < count {
        assert!(Instant::now() < deadline, "the resolver never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn refresh_reports_a_branch_switch_and_nothing_else() {
    let root = TempDir::new().unwrap();
    let (_, folder, git_dir) = sibling(root.path(), "one");
    let worktrees = Worktrees::start();
    let changes = watched(&worktrees);
    assert_eq!(worktrees.get(&folder), None);
    changes.recv_timeout(WAIT).unwrap();

    // Same branch: no change.
    worktrees.refresh(&folder);
    assert!(changes.recv_timeout(Duration::from_millis(200)).is_err());

    replace(&git_dir.join("HEAD"), "ref: refs/heads/two\n");
    worktrees.refresh(&folder);
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    let branch = worktrees
        .get(&folder)
        .and_then(|resolution| resolution.worktree)
        .and_then(|worktree| worktree.branch);
    assert_eq!(branch.as_deref(), Some("two"));
}

#[test]
fn an_inert_cache_never_resolves() {
    let worktrees = Worktrees::inert();
    let root = TempDir::new().unwrap();
    let (_, folder, _) = sibling(root.path(), "one");
    worktrees.refresh(&folder);
    assert_eq!(worktrees.get(&folder), None);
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

/// The files real `git` writes match what the resolver reads, and the worktrees share the main
/// worktree's key without the test resolving symlinks itself. Skipped where `git` is missing.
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

    let key = resolve_folder(&main).unwrap().key;
    let sibling = resolve_folder(&root.path().join("repos/app-feature")).unwrap();
    assert_eq!(sibling.key, key);
    assert_eq!(
        sibling
            .worktree
            .and_then(|worktree| worktree.branch)
            .as_deref(),
        Some("feature")
    );
    let nested = resolve_folder(&main.join(".claude/worktrees/x")).unwrap();
    assert_eq!(nested.key, key);
    assert_eq!(nested.worktree.and_then(|worktree| worktree.branch), None);

    // Folders inside each, as git finds them.
    for (folder, name) in [
        (
            root.path().join("repos/app-feature/services/api"),
            "app-feature",
        ),
        (main.join(".claude/worktrees/x/services/api"), "x"),
    ] {
        fs::create_dir_all(&folder).unwrap();
        let inside = resolve_folder(&folder).unwrap();
        assert_eq!(inside.key, key, "{}", folder.display());
        assert_eq!(worktree_name(&inside), Some(name));
    }
    let docs = main.join("docs/design");
    fs::create_dir_all(&docs).unwrap();
    let inside = resolve_folder(&docs).unwrap();
    assert_eq!(
        (inside.key, inside.path, inside.worktree),
        (key, main, None)
    );
}

fn worktree_name(resolution: &Resolution) -> Option<&str> {
    resolution
        .worktree
        .as_ref()
        .map(|worktree| worktree.name.as_str())
}

/// No home directory in the way, and room to walk up.
fn unbounded() -> Bounds {
    Bounds::new(None, super::MAX_WALK_UP)
}

/// Bounds with `home` as the home directory.
fn at_home(home: &Path) -> Bounds {
    Bounds::new(group_key(home).unwrap(), super::MAX_WALK_UP)
}

#[test]
fn a_subfolder_of_the_main_checkout_belongs_to_it() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = existing(&main, "docs/design/x");

    let resolution = resolve_folder_within(&folder, &unbounded()).unwrap();
    assert_eq!(resolution.key, group_key(&main).unwrap().unwrap());
    assert_eq!(resolution.path, main, "the root, as the folder was written");
    assert_eq!(resolution.worktree, None);
    assert!(resolution.repository && !resolution.missing);

    // Through a symlinked parent, the root is still shown as written.
    let link = root.path().join("link");
    std::os::unix::fs::symlink(root.path().join("repos"), &link).unwrap();
    let via_link = resolve_folder_within(&link.join("app/docs/design/x"), &unbounded()).unwrap();
    assert_eq!(via_link.key, resolution.key);
    assert_eq!(via_link.path, link.join("app"));
}

#[test]
fn a_subfolder_of_a_sibling_worktree_belongs_to_the_main_worktree() {
    let root = TempDir::new().unwrap();
    let (main, folder, _) = sibling(root.path(), "feature/login");
    let inside = existing(&folder, "services/api");

    let resolution = resolve_folder_within(&inside, &unbounded()).unwrap();
    assert_eq!(resolution.key, group_key(&main).unwrap().unwrap());
    assert_eq!(resolution.path, main);
    assert_eq!(worktree_name(&resolution), Some("app-feature"));
    assert_eq!(
        resolution.worktree.unwrap().branch.as_deref(),
        Some("feature/login")
    );
}

/// A Claude Code worktree `<main>/.claude/worktrees/x` with a relative `gitdir`.
fn claude_worktree(main: &Path) -> PathBuf {
    let folder = main.join(".claude/worktrees/x");
    add_worktree(
        main,
        "x",
        &folder,
        "../../../.git/worktrees/x",
        "ref: refs/heads/x-branch\n",
    );
    folder
}

#[test]
fn a_subfolder_of_a_claude_code_worktree_belongs_to_its_repository() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = claude_worktree(&main);
    let inside = existing(&folder, "services/api");

    let resolution = resolve_folder_within(&inside, &unbounded()).unwrap();
    assert_eq!(resolution.key, group_key(&main).unwrap().unwrap());
    assert_eq!(worktree_name(&resolution), Some("x"));
    assert_eq!(
        resolution.worktree.unwrap().branch.as_deref(),
        Some("x-branch")
    );
}

#[test]
fn a_deleted_claude_code_worktree_belongs_to_its_repository_by_its_path() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let key = group_key(&main).unwrap().unwrap();
    for folder in [
        main.join(".claude/worktrees/x"),
        main.join(".claude/worktrees/x/services/api"),
    ] {
        let resolution = resolve_folder_within(&folder, &unbounded()).unwrap();
        assert_eq!(resolution.key, key, "{}", folder.display());
        assert_eq!(resolution.path, main);
        assert_eq!(worktree_name(&resolution), Some("x"));
        assert!(resolution.missing && resolution.repository);
    }

    // Still there, but its git files are gone (`git worktree prune`): the folder exists, so the
    // disk places it, and its broken `.git` file stops the walk as it stops git.
    let pruned = claude_worktree(&main);
    fs::remove_dir_all(main.join(".git/worktrees/x")).unwrap();
    let resolution = resolve_folder_within(&pruned, &unbounded()).unwrap();
    assert_eq!(resolution.key, group_key(&pruned).unwrap().unwrap());
    assert!(!resolution.missing && !resolution.repository);

    // The repository itself is gone: grouped under where it was.
    let gone = root.path().join("repos/gone/.claude/worktrees/y/src");
    let resolution = resolve_folder_within(&gone, &unbounded()).unwrap();
    assert_eq!(resolution.key, root.path().join("repos/gone"));
    assert_eq!(worktree_name(&resolution), Some("y"));

    // Not a worktree path: as written.
    for path in [
        ".claude/worktrees",
        ".claude/worktrees-x/y",
        "claude/worktrees/x",
    ] {
        let folder = root.path().join("repos/other").join(path);
        let resolution = resolve_folder_within(&folder, &unbounded()).unwrap();
        assert_eq!(resolution.key, folder, "{path}");
        assert!(!resolution.repository);
    }
}

#[test]
fn the_walk_up_stops_at_the_depth_cap() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let deep = existing(&main, "a/b/c/d");
    let at = |max_depth| resolve_folder_within(&deep, &Bounds::new(None, max_depth)).unwrap();
    let short = at(3);
    assert_eq!(
        short.key,
        group_key(&deep).unwrap().unwrap(),
        "four up: not reached"
    );
    assert!(!short.repository);
    let enough = at(4);
    assert_eq!(enough.key, group_key(&main).unwrap().unwrap());
    assert!(enough.repository);
}

#[test]
fn the_walk_up_never_looks_at_the_home_directory_or_above() {
    // A dotfiles repository at home, and one above it: neither takes the folders below home.
    let root = TempDir::new().unwrap();
    let above = root.path().join("users");
    git_directory(&above);
    let home = above.join("someone");
    git_directory(&home);
    let folder = existing(&home, "notes/today");
    let bounds = at_home(&home);

    let resolution = resolve_folder_within(&folder, &bounds).unwrap();
    assert_eq!(resolution.key, group_key(&folder).unwrap().unwrap());
    assert!(!resolution.repository);

    // A session at home itself is in the dotfiles repository.
    let at_home = resolve_folder_within(&home, &bounds).unwrap();
    assert_eq!(at_home.key, bounds.home.clone().unwrap());
    assert!(at_home.repository);

    // A repository below home is found as usual.
    let main = main_repo(&home);
    let inside = existing(&main, "src");
    assert_eq!(
        resolve_folder_within(&inside, &bounds).unwrap().key,
        group_key(&main).unwrap().unwrap()
    );
}

/// Runs `resolve_folder_within` on another thread and fails if it does not return within
/// [`WAIT`].
fn resolve_within_wait(folder: &Path) -> Result<Resolution, Unreadable> {
    let (sender, receiver) = mpsc::channel();
    let folder = folder.to_path_buf();
    std::thread::spawn(move || {
        let _ = sender.send(resolve_folder_within(&folder, &unbounded()));
    });
    receiver.recv_timeout(WAIT).expect("resolution hung")
}

#[test]
fn a_fifo_git_in_an_ancestor_is_passed_over_without_hanging() {
    // `<main>/pkg/.git` is a FIFO: git passes over it and finds `<main>`. A blocking open for
    // reading would wait for a writer forever; the walk tells its type by `stat`, and opens only
    // regular files, non-blocking.
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    mkfifo(&main.join("pkg/.git"));
    let folder = existing(&main, "pkg/src");
    let resolution = resolve_within_wait(&folder).unwrap();
    assert_eq!(resolution.key, group_key(&main).unwrap().unwrap());

    // With no repository above it, the folder stands for itself.
    let lonely = root.path().join("lonely");
    mkfifo(&lonely.join(".git"));
    let inside = existing(&lonely, "src");
    let resolution = resolve_within_wait(&inside).unwrap();
    assert!(!resolution.repository);
}

/// Folders' answers kept in memory, as the app's [`FolderMemory`] keeps them on disk.
#[derive(Default)]
struct Remembered(std::sync::Mutex<std::collections::HashMap<PathBuf, Saved>>);

impl Memory for Remembered {
    fn recall(&self, folder: &Path) -> Option<Saved> {
        self.0.lock().unwrap().get(folder).cloned()
    }
    fn forget(&self, folder: &Path) {
        self.0.lock().unwrap().remove(folder);
    }
    fn remember(&self, folder: &Path, saved: &Saved) {
        self.0
            .lock()
            .unwrap()
            .insert(folder.to_path_buf(), saved.clone());
    }
}

/// Waits until `worktrees` shows `folder` with an answer `done` accepts.
fn wait_until(
    worktrees: &Worktrees,
    folder: &Path,
    done: impl Fn(&Resolution) -> bool,
) -> Resolution {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(resolution) = worktrees.get(folder).filter(|resolution| done(resolution)) {
            return resolution;
        }
        assert!(
            Instant::now() < deadline,
            "no such answer for {}",
            folder.display()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_deleted_sibling_worktree_keeps_its_saved_answer_across_a_reopen() {
    let root = TempDir::new().unwrap();
    let (main, folder, git_dir) = sibling(root.path(), "feature");
    let inside = existing(&folder, "services/api");
    let key = group_key(&main).unwrap().unwrap();
    let database = root.path().join("data/folders.db");
    let remembering = || {
        Worktrees::start_with_memory(
            resolve_folder,
            Duration::from_millis(20),
            Some(Box::new(FolderMemory::at(database.clone()))),
        )
    };

    let worktrees = remembering();
    for folder in [&folder, &inside] {
        let resolution = wait_until(&worktrees, folder, |_| true);
        assert_eq!(resolution.key, key);
    }
    drop(worktrees);

    // The worktree is removed (`git worktree remove`), then the app restarts.
    fs::remove_dir_all(&folder).unwrap();
    fs::remove_dir_all(&git_dir).unwrap();
    let worktrees = remembering();
    for folder in [&folder, &inside] {
        let resolution = wait_until(&worktrees, folder, |_| true);
        assert_eq!(resolution.key, key, "{}", folder.display());
        assert_eq!(resolution.path, main);
        assert_eq!(worktree_name(&resolution), Some("app-feature"));
        assert_eq!(
            resolution.worktree.unwrap().branch.as_deref(),
            Some("feature"),
            "the same label as before"
        );
        assert!(resolution.missing && resolution.repository);
    }

    // The folder comes back as a plain folder: the disk's definite answer wins, and the saved
    // one is dropped (only answers in a repository are kept).
    fs::create_dir_all(&folder).unwrap();
    let own = group_key(&folder).unwrap().unwrap();
    let plain = wait_until(&worktrees, &folder, |resolution| !resolution.missing);
    assert_eq!(
        (plain.key.as_path(), plain.repository),
        (own.as_path(), false)
    );
    drop(worktrees);
    let memory = FolderMemory::at(database.clone());
    assert_eq!(memory.recall(&folder), None);
    assert!(memory.recall(&inside).is_some(), "still saved");
}

#[test]
fn a_saved_answer_comes_before_the_path_and_never_before_the_disk() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let other = main_repo(&root.path().join("elsewhere"));
    let folder = main.join(".claude/worktrees/x");
    // Saved: the folder was in another repository (a worktree moved by hand).
    let memory = Remembered::default();
    memory.remember(
        &folder,
        &Saved {
            key: other.clone(),
            path: other.clone(),
            worktree: Some("x".to_owned()),
            branch: None,
        },
    );
    let worktrees = Worktrees::start_with_memory(
        resolve_folder,
        Duration::from_millis(20),
        Some(Box::new(memory)),
    );
    let missing = wait_until(&worktrees, &folder, |_| true);
    assert_eq!(
        (missing.key.as_path(), missing.missing),
        (other.as_path(), true)
    );

    // It exists again, as a worktree of `main`: the disk wins.
    claude_worktree(&main);
    let resolved = wait_until(&worktrees, &folder, |resolution| !resolution.missing);
    assert_eq!(resolved.key, group_key(&main).unwrap().unwrap());
}

#[test]
fn saved_answers_survive_a_reopen_and_skip_paths_that_are_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let root = TempDir::new().unwrap();
    let database = root.path().join("data/folders.db");
    let folder = Path::new("/repos/app-feature/src");
    let saved = Saved {
        key: PathBuf::from("/repos/app"),
        path: PathBuf::from("/repos/app"),
        worktree: Some("app-feature".to_owned()),
        branch: Some("feature".to_owned()),
    };
    FolderMemory::at(database.clone()).remember(folder, &saved);
    let reopened = FolderMemory::at(database.clone());
    assert_eq!(reopened.recall(folder), Some(saved.clone()));
    let replaced = Saved {
        worktree: None,
        ..saved
    };
    reopened.remember(folder, &replaced);
    assert_eq!(reopened.recall(folder), Some(replaced.clone()));
    reopened.forget(folder);
    assert_eq!(reopened.recall(folder), None);
    reopened.remember(folder, &replaced);

    let odd = Path::new(std::ffi::OsStr::from_bytes(b"/repos/\xff"));
    reopened.remember(odd, &replaced);
    assert_eq!(reopened.recall(odd), None);
    assert_eq!(
        fs::metadata(root.path().join("data"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );

    // A database this build cannot read is left alone: nothing is recalled.
    let newer = root.path().join("newer.db");
    rusqlite::Connection::open(&newer)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let refused = FolderMemory::at(newer);
    assert_eq!(refused.recall(folder), None);
    refused.remember(folder, &replaced);
    assert_eq!(refused.recall(folder), None);
}

#[test]
fn the_path_never_makes_up_a_repository_or_reaches_home() {
    let root = TempDir::new().unwrap();
    let home = existing(root.path(), "home/someone");
    let bounds = at_home(&home);

    // `~/.claude/worktrees/feature-x/src`, deleted: home is no repository's root.
    let under_home = home.join(".claude/worktrees/feature-x/src");
    let resolution = resolve_folder_within(&under_home, &bounds).unwrap();
    assert_eq!(resolution.key, under_home);
    assert!(resolution.missing && !resolution.repository);

    // Not even when home is a dotfiles repository.
    git_directory(&home);
    let resolution = resolve_folder_within(&under_home, &bounds).unwrap();
    assert!(!resolution.repository, "{resolution:?}");

    // A plain folder that exists under such a path is placed by the disk alone (here: in no
    // repository, since the walk stops before home).
    let plain = existing(&home, ".claude/worktrees/plain-y");
    let resolution = resolve_folder_within(&plain, &bounds).unwrap();
    assert_eq!(resolution.key, group_key(&plain).unwrap().unwrap());
    assert!(!resolution.repository && !resolution.missing);

    // `<notes>/.claude/worktrees/z`, deleted, where `notes` exists but is in no repository.
    let notes = existing(&home, "notes");
    let resolution = resolve_folder_within(&notes.join(".claude/worktrees/z"), &bounds).unwrap();
    assert!(resolution.missing && !resolution.repository);
    assert_eq!(resolution.key, notes.join(".claude/worktrees/z"));

    // A repository below home keeps its deleted worktrees.
    let main = main_repo(&home);
    let resolution = resolve_folder_within(&main.join(".claude/worktrees/z"), &bounds).unwrap();
    assert_eq!(resolution.key, group_key(&main).unwrap().unwrap());
    assert!(resolution.repository && resolution.missing);
}

#[test]
fn a_symlink_into_a_repository_shows_the_repository_not_the_links_parent() {
    // `<home>/packages` -> `<main>/packages`: the folder `<home>/packages/web` is in `main`, and
    // taking one component off the written path would show `<home>`.
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    existing(&main, "packages/web");
    let home = existing(root.path(), "home");
    std::os::unix::fs::symlink(main.join("packages"), home.join("packages")).unwrap();

    let resolution = resolve_folder_within(&home.join("packages/web"), &unbounded()).unwrap();
    let key = group_key(&main).unwrap().unwrap();
    assert_eq!(resolution.key, key);
    assert_eq!(
        resolution.path, key,
        "the root itself, never the link's parent"
    );
}

/// The folder [`deleting_walk`] deletes once the walk has looked at it and moved up.
static DELETE_MID_WALK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// `st_dev`, except that the first look past the folder in [`DELETE_MID_WALK`] deletes it.
fn deletes_mid_walk(path: &Path) -> Result<Option<u64>, Unreadable> {
    let mut target = DELETE_MID_WALK.lock().unwrap();
    if let Some(folder) = target.as_ref()
        && let Ok(canonical) = fs::canonicalize(folder)
        && canonical != path
    {
        fs::remove_dir_all(folder).unwrap();
        *target = None;
    }
    super::device(path)
}

/// [`resolve_folder_within`] with [`deletes_mid_walk`].
fn deleting_walk(folder: &Path) -> Result<Resolution, Unreadable> {
    let mut bounds = unbounded();
    bounds.volume_of = deletes_mid_walk;
    resolve_folder_within(folder, &bounds)
}

#[test]
fn a_folder_deleted_during_the_walk_is_missing_and_keeps_its_saved_answer() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let folder = existing(&main, "docs/old");
    let database = root.path().join("data/folders.db");
    let saved = Saved {
        key: PathBuf::from("/repos/app"),
        path: PathBuf::from("/repos/app"),
        worktree: Some("feature-x".to_owned()),
        branch: Some("feature-x".to_owned()),
    };
    FolderMemory::at(database.clone()).remember(&folder, &saved);

    // Directly: the walk found `main`, but the folder was gone by then.
    *DELETE_MID_WALK.lock().unwrap() = Some(folder.clone());
    let resolution = deleting_walk(&folder).unwrap();
    assert!(
        DELETE_MID_WALK.lock().unwrap().is_none(),
        "deleted mid-walk"
    );
    assert!(resolution.missing, "{resolution:?}");

    // Through the resolver threads: shown by its saved answer, which is kept.
    fs::create_dir_all(&folder).unwrap();
    *DELETE_MID_WALK.lock().unwrap() = Some(folder.clone());
    let worktrees = Worktrees::start_with_memory(
        deleting_walk,
        Duration::from_secs(60),
        Some(Box::new(FolderMemory::at(database.clone()))),
    );
    let shown = wait_until(&worktrees, &folder, |_| true);
    assert_eq!(
        (shown.key.as_path(), shown.missing),
        (saved.key.as_path(), true)
    );
    drop(worktrees);
    assert_eq!(FolderMemory::at(database).recall(&folder), Some(saved));
}

/// The folder [`split_volume`] treats as a mount point.
static MOUNT_POINT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// `st_dev`, but the folder in [`MOUNT_POINT`] and everything under it is on another volume.
fn split_volume(path: &Path) -> Result<Option<u64>, Unreadable> {
    let mounted = MOUNT_POINT
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|mount| path.starts_with(mount));
    Ok(super::device(path)?.map(|device| if mounted { device ^ 1 } else { device }))
}

#[test]
fn the_walk_up_never_crosses_onto_another_volume() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    let mount = existing(&main, "volume");
    let folder = existing(&mount, "src");
    *MOUNT_POINT.lock().unwrap() = Some(group_key(&mount).unwrap().unwrap());
    let mut bounds = unbounded();
    bounds.volume_of = split_volume;

    let resolution = resolve_folder_within(&folder, &bounds).unwrap();
    assert_eq!(resolution.key, group_key(&folder).unwrap().unwrap());
    assert!(!resolution.repository, "crossed the mount point");
    // On one volume, the same walk finds the repository.
    assert!(
        resolve_folder_within(&folder, &unbounded())
            .unwrap()
            .repository
    );
}

#[test]
fn the_walk_up_from_home_or_below_never_goes_above_home() {
    // No repository at home, one above it.
    let root = TempDir::new().unwrap();
    let above = existing(root.path(), "users");
    git_directory(&above);
    let home = existing(&above, "someone");
    let bounds = at_home(&home);

    for folder in [home.clone(), existing(&home, "notes")] {
        let resolution = resolve_folder_within(&folder, &bounds).unwrap();
        assert_eq!(resolution.key, group_key(&folder).unwrap().unwrap());
        assert!(!resolution.repository, "{}", folder.display());
    }
    // Without the home directory in the way, the walk finds the repository above.
    assert!(
        resolve_folder_within(&home, &unbounded())
            .unwrap()
            .repository
    );
}

#[test]
fn a_git_directory_git_would_not_take_is_passed_over() {
    let root = TempDir::new().unwrap();
    let main = main_repo(root.path());
    for (name, head) in [
        ("empty", None),
        ("no-objects", Some("ref: refs/heads/main\n")),
        ("bad-head", Some("not a ref\n")),
    ] {
        let package = existing(&main, name);
        fs::create_dir_all(package.join(".git")).unwrap();
        if let Some(head) = head {
            write(&package.join(".git/HEAD"), head);
            if name != "no-objects" {
                fs::create_dir_all(package.join(".git/objects")).unwrap();
            }
            fs::create_dir_all(package.join(".git/refs")).unwrap();
        }
        let inside = existing(&package, "src");
        let resolution = resolve_folder_within(&inside, &unbounded()).unwrap();
        assert_eq!(
            resolution.key,
            group_key(&main).unwrap().unwrap(),
            "{name}: passed over to the repository above"
        );
    }

    // A detached HEAD (an object id) is a git directory.
    let detached = existing(&main, "detached");
    git_directory(&detached);
    write(
        &detached.join(".git/HEAD"),
        "0123456789abcdef0123456789abcdef01234567\n",
    );
    let resolution = resolve_folder_within(&detached, &unbounded()).unwrap();
    assert_eq!(resolution.key, group_key(&detached).unwrap().unwrap());
    assert!(resolution.repository);
}

#[test]
fn an_unreadable_folder_shows_its_saved_answer() {
    fn unreadable(_: &Path) -> Result<Resolution, Unreadable> {
        Err(Unreadable)
    }
    let folder = PathBuf::from("/repos/app-feature/src");
    let memory = Remembered::default();
    let saved = Saved {
        key: PathBuf::from("/repos/app"),
        path: PathBuf::from("/repos/app"),
        worktree: Some("app-feature".to_owned()),
        branch: Some("feature".to_owned()),
    };
    memory.remember(&folder, &saved);
    let worktrees =
        Worktrees::start_with_memory(unreadable, Duration::from_secs(60), Some(Box::new(memory)));
    let shown = wait_until(&worktrees, &folder, |_| true);
    assert_eq!(shown.key, saved.key);
    assert_eq!(shown.worktree.unwrap().branch, saved.branch);
}

#[test]
fn a_locked_folder_database_is_skipped_quickly() {
    let root = TempDir::new().unwrap();
    let database = root.path().join("folders.db");
    let folder = Path::new("/repos/app/src");
    let saved = Saved {
        key: PathBuf::from("/repos/app"),
        path: PathBuf::from("/repos/app"),
        worktree: None,
        branch: None,
    };
    let memory = FolderMemory::at(database.clone());
    memory.remember(folder, &saved);

    let locker = rusqlite::Connection::open(&database).unwrap();
    locker.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let started = Instant::now();
    assert_eq!(memory.recall(folder), None, "skipped while locked");
    memory.remember(Path::new("/repos/other"), &saved);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "waited {:?}",
        started.elapsed()
    );
    locker.execute_batch("ROLLBACK").unwrap();
    assert_eq!(memory.recall(folder), Some(saved));
    assert_eq!(memory.recall(Path::new("/repos/other")), None, "skipped");
}

#[test]
fn a_branch_reread_after_the_worktree_is_removed_keeps_its_label() {
    let root = TempDir::new().unwrap();
    let (_, folder, git_dir) = sibling(root.path(), "feature");
    let database = root.path().join("data/folders.db");
    let worktrees = Worktrees::start_with_memory(
        resolve_folder,
        Duration::from_secs(60),
        Some(Box::new(FolderMemory::at(database.clone()))),
    );
    let changes = watched(&worktrees);
    wait_until(&worktrees, &folder, |_| true);
    changes.recv_timeout(WAIT).unwrap();

    // Mid-removal: `HEAD` is gone, its folder not yet. A re-read then is no switch to detached.
    fs::remove_file(git_dir.join("HEAD")).unwrap();
    worktrees.refresh(&folder);
    assert!(
        changes.recv_timeout(Duration::from_millis(300)).is_err(),
        "a missing HEAD is no branch change"
    );
    write(&git_dir.join("HEAD"), "ref: refs/heads/feature\n");

    // `git worktree remove`: the folder and its git directory go; a re-read comes after.
    fs::remove_dir_all(&folder).unwrap();
    fs::remove_dir_all(&git_dir).unwrap();
    worktrees.refresh(&folder);
    assert!(
        changes.recv_timeout(Duration::from_millis(300)).is_err(),
        "no branch change"
    );
    let shown = worktrees.get(&folder).unwrap();
    assert_eq!(shown.worktree.unwrap().branch.as_deref(), Some("feature"));
    drop(worktrees);
    let saved = FolderMemory::at(database).recall(&folder).unwrap();
    assert_eq!(saved.branch.as_deref(), Some("feature"));
}

/// Opens [`hangs_on_stuck`]'s gate.
static STUCK_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Resolves every folder at once, except one named `stuck`, held until [`STUCK_GATE`] opens.
fn hangs_on_stuck(folder: &Path) -> Result<Resolution, Unreadable> {
    if folder.ends_with("stuck") {
        while !*STUCK_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    resolve_folder(folder)
}

#[test]
fn a_folder_not_looked_at_in_time_reads_as_unreadable_and_is_reported() {
    let root = TempDir::new().unwrap();
    let stuck = existing(root.path(), "stuck");
    let worktrees = Worktrees::start_with(hangs_on_stuck, Duration::from_secs(60));
    worktrees.set_slow_after(Duration::from_millis(50));
    let changes = watched(&worktrees);

    assert_eq!(worktrees.look(&stuck), super::Look::Pending);
    // Reported once it is overdue, without its answer.
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), stuck);
    assert_eq!(worktrees.look(&stuck), super::Look::Unreadable);
    assert!(
        changes.recv_timeout(Duration::from_millis(200)).is_err(),
        "reported once"
    );

    // The mount answers: the real answer replaces it.
    *STUCK_GATE.lock().unwrap() = true;
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), stuck);
    assert!(matches!(worktrees.look(&stuck), super::Look::Answer(_)));
}

/// Opens [`hangs_on_dead`]'s gate.
static DEAD_GATE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
/// When [`hangs_on_dead`] started on each folder it holds.
static DEAD_STARTS: std::sync::Mutex<Vec<(PathBuf, Instant)>> = std::sync::Mutex::new(Vec::new());

/// Resolves every folder at once, except those named `dead-…`, held until [`DEAD_GATE`] opens:
/// folders on mounts that do not answer.
fn hangs_on_dead(folder: &Path) -> Result<Resolution, Unreadable> {
    let dead = folder
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("dead-"));
    if dead {
        DEAD_STARTS
            .lock()
            .unwrap()
            .push((folder.to_path_buf(), Instant::now()));
        while !*DEAD_GATE.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    resolve_folder(folder)
}

#[test]
fn with_every_thread_stuck_the_stuck_folders_are_reported_and_a_queued_one_waits() {
    let root = TempDir::new().unwrap();
    let slow_after = Duration::from_millis(100);
    let worktrees = Worktrees::start_with(hangs_on_dead, Duration::from_secs(60));
    worktrees.set_slow_after(slow_after);
    let changes = watched(&worktrees);
    let dead: Vec<PathBuf> = (0..RESOLVER_THREADS)
        .map(|index| existing(root.path(), &format!("dead-{index}")))
        .collect();
    for folder in &dead {
        assert_eq!(worktrees.look(folder), super::Look::Pending);
    }
    let deadline = Instant::now() + WAIT;
    while DEAD_STARTS.lock().unwrap().len() < dead.len() {
        assert!(Instant::now() < deadline, "the threads were never held");
        std::thread::sleep(Duration::from_millis(2));
    }
    // Every thread is held: a healthy repository queued now is not read.
    let healthy = main_repo(root.path());
    let queued_at = Instant::now();
    assert_eq!(worktrees.look(&healthy), super::Look::Pending);

    // Each stuck folder is reported once it has held its thread for `slow_after`, though no
    // thread is free to report it.
    let mut reported = Vec::new();
    while reported.len() < dead.len() {
        let folder = changes
            .recv_timeout(WAIT)
            .expect("reported while every thread is held");
        let at = Instant::now();
        let started = DEAD_STARTS
            .lock()
            .unwrap()
            .iter()
            .find(|(dead, _)| *dead == folder)
            .map_or_else(|| panic!("{folder:?} reported"), |(_, at)| *at);
        assert!(at >= started + slow_after, "not before it is overdue");
        assert_eq!(worktrees.look(&folder), super::Look::Unreadable);
        reported.push(folder);
    }
    reported.sort();
    assert_eq!(reported, dead, "each once");

    // Queued for longer than `slow_after`, but never looked at: still pending, never reported.
    std::thread::sleep((slow_after * 3).saturating_sub(queued_at.elapsed()));
    assert_eq!(worktrees.look(&healthy), super::Look::Pending);
    assert!(changes.try_recv().is_err());

    // A thread frees up: the healthy repository is read, and its answer arrives. (On a loaded
    // machine the read itself may outlast `slow_after`, and be reported overdue first.)
    *DEAD_GATE.lock().unwrap() = true;
    let deadline = Instant::now() + WAIT;
    let resolution = loop {
        assert!(
            Instant::now() < deadline,
            "the healthy repository was never read"
        );
        if changes.recv_timeout(WAIT).unwrap() == healthy
            && let super::Look::Answer(resolution) = worktrees.look(&healthy)
        {
            break resolution;
        }
    };
    assert!(resolution.repository);
}

#[test]
fn a_first_read_that_finds_a_folder_unreadable_is_reported() {
    fn failing(_: &Path) -> Result<Resolution, Unreadable> {
        Err(Unreadable)
    }
    let worktrees = Worktrees::start_with(failing, Duration::from_secs(60));
    let changes = watched(&worktrees);
    let root = TempDir::new().unwrap();
    let folder = existing(root.path(), "app");
    assert_eq!(worktrees.look(&folder), super::Look::Pending);
    // No longer pending: whoever waits on it is told, so it can pass it over.
    assert_eq!(changes.recv_timeout(WAIT).unwrap(), folder);
    assert_eq!(worktrees.look(&folder), super::Look::Unreadable);
}
