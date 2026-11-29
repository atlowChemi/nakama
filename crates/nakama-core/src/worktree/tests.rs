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
    LinkedWorktree, RESOLVER_THREADS, Resolution, Unreadable, Worktrees, group_key,
    linked_worktree, resolve_folder,
};

/// Long enough for the resolver thread on a loaded machine; tests only wait this long on failure.
const WAIT: Duration = Duration::from_secs(10);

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

    // One lookup only, as for an idle session listed once: the retry still happens.
    assert_eq!(worktrees.get(folder), None);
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
    let deadline = Instant::now() + WAIT;
    let mut index = 0;
    loop {
        assert!(Instant::now() < deadline, "the retry never came due");
        let busy = existing(root.path(), &format!("busy-{index}"));
        index += 1;
        assert_eq!(worktrees.get(&busy), None);
        if changes.try_iter().any(|folder| folder == flaky) {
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
}
