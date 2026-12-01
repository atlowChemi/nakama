//! Which repository a project folder belongs to, for grouping on Home (PRD 07 FR-5).
//!
//! A session's folder may be a repository's root, a folder inside one, a linked git worktree
//! (`git worktree add ../app-feature`, or a Claude Code worktree under
//! `<repo>/.claude/worktrees/<name>`), or a folder inside a linked worktree. All of them belong to
//! the repository's main worktree. [`resolve_folder`] finds it by reading a few small files,
//! without running `git`:
//!
//! 1. From the folder, walk up to the nearest folder that has a `.git`, as git does. The walk
//!    never looks at the home directory or above it, never crosses onto another volume, and goes
//!    at most [`MAX_WALK_UP`] folders up. A `.git` that is neither a directory nor a regular file
//!    (a FIFO) is passed over, as git passes it over.
//! 2. A `.git` *directory* that git would take for one (a valid `HEAD`, `objects` and `refs`)
//!    makes that folder a main worktree; any other `.git` directory is passed over, as git passes
//!    it over. A `.git` *file* holds
//!    `gitdir: <path>`, the worktree's own git directory, and [`linked_worktree`] goes on:
//! 3. `<path>/commondir` names the git directory it shares with the main worktree.
//! 4. That common directory is a `.git` directory, and its parent is the main worktree.
//!
//! A `.git` file whose git directory has no `commondir` (a submodule, whose `.git` points into
//! `.git/modules/`, or a repository made with `--separate-git-dir`), or whose common directory is
//! not named `.git` (a bare repository, or the worktrees of a `--separate-git-dir` repository),
//! makes its folder a repository of its own. A malformed `.git` file, or one whose git directory
//! is gone, stops the walk as it stops git: the folder stands for itself. So does a folder in no
//! repository. These files are the user's own, and what they say only decides which card a
//! session shows on and the label on its row: nothing in them is ever run.
//!
//! When the folder is gone, a path with `/.claude/worktrees/<name>` in it still belongs to the
//! folder before `/.claude/worktrees/`, when that is a repository (or gone too) below the home
//! directory: a Claude Code worktree that was deleted keeps its card ([`claude_code_worktree`]).
//!
//! Every file is opened non-blocking and read only if it is a regular file, so a FIFO cannot hang
//! the read. A slow or stuck mount still can, so resolution never runs on a caller's thread:
//! [`Worktrees`] resolves folders on threads of its own, tells the app when an answer changes,
//! and remembers definite answers ([`Memory`]) so a folder that was deleted since keeps its card.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The longest a `.git`, `commondir` or `HEAD` file is read: each holds one short line.
const MAX_FILE_BYTES: u64 = 4096;

/// How many folders up from a project folder its repository's root is looked for. Deeper
/// folders than this stand for themselves.
pub const MAX_WALK_UP: usize = 40;

/// How long a folder that could not be read waits before it is tried again.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);

/// How long a folder that does not exist waits before it is looked at again: it may be on a
/// volume that is not mounted yet. Ten times [`RETRY_AFTER`].
pub const MISSING_RETRY_AFTER: Duration = missing_retry_after(RETRY_AFTER);

/// The wait for a missing folder, for a given wait for an unreadable one.
const fn missing_retry_after(retry_after: Duration) -> Duration {
    retry_after.saturating_mul(10)
}

/// A read that failed for a reason that may pass (permissions, I/O errors, a volume not mounted
/// yet): the answer is unknown, not "no", so it is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// A folder that is a linked worktree of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWorktree {
    /// The repository's main worktree, as the worktree's git files name it.
    pub main: PathBuf,
    /// The branch checked out in it, from its `HEAD`; `None` when `HEAD` is detached or unreadable.
    pub branch: Option<String>,
    /// The worktree's own git directory, where its `HEAD` lives.
    git_dir: PathBuf,
}

/// Where Home puts a project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// What sessions are grouped by: the repository's main worktree, or the folder itself when it
    /// is in no repository, with symlinks resolved (`fs::canonicalize`; the path as written when
    /// that fails), so one repository reached through two paths is one card.
    pub key: PathBuf,
    /// The same folder, to show: the main worktree as the worktree's git files name it, the
    /// repository's root as the folder was written, or the folder as the agent reported it.
    pub path: PathBuf,
    /// Set when the folder is in a linked worktree (or was, as far as the path or a saved answer
    /// tells).
    pub worktree: Option<Worktree>,
    /// The folder does not exist (yet): perhaps on a volume not mounted, or deleted. `key` and
    /// `path` are the best answer without it (a saved answer, the Claude Code worktree path, or
    /// the folder as written), and the folder is looked at again later.
    pub missing: bool,
    /// Whether the folder is in a git repository: one was found on disk, or, for a folder that is
    /// gone, its path or a saved answer says so. A session whose project folder is in none is placed by the first folder it
    /// worked in that is.
    pub repository: bool,
}

/// A linked worktree, to tell its sessions apart from the rest of the repository's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The worktree folder's own name, such as `app-feature`.
    pub name: String,
    /// The branch checked out in it, when `HEAD` names one.
    pub branch: Option<String>,
    /// Where its `HEAD` is read again; `None` when the worktree is known only from its path or a
    /// saved answer.
    git_dir: Option<PathBuf>,
}

/// Whether `folder` is itself a linked git worktree, and of which main worktree (module
/// documentation). Reads at most four small files and never runs `git`, nor looks at the
/// folder's parents. `Ok(None)` is a definite "no"; a read that failed for a reason that may pass
/// is [`Unreadable`].
///
/// # Errors
///
/// [`Unreadable`] when a file could not be read for a reason other than its absence.
pub fn linked_worktree(folder: &Path) -> Result<Option<LinkedWorktree>, Unreadable> {
    if !folder.is_absolute() {
        return Ok(None);
    }
    let Some(git_dir) = git_file_target(folder)? else {
        return Ok(None);
    };
    linked_through(folder, git_dir)
}

/// The git directory `<folder>/.git` names when it is a regular file holding `gitdir: <path>`.
/// `None` when it is missing, not a regular file, or malformed.
fn git_file_target(folder: &Path) -> Result<Option<PathBuf>, Unreadable> {
    Ok(read_line(&folder.join(".git"))?.and_then(|line| {
        line.strip_prefix("gitdir:")
            .and_then(|path| resolve(folder, path.trim()))
    }))
}

/// Whether `folder`, whose `.git` file names `git_dir`, is a linked worktree.
fn linked_through(folder: &Path, git_dir: PathBuf) -> Result<Option<LinkedWorktree>, Unreadable> {
    // A submodule's git directory has no `commondir`: it shares nothing.
    let Some(common) =
        read_line(&git_dir.join("commondir"))?.and_then(|common| resolve(&git_dir, &common))
    else {
        return Ok(None);
    };
    // A bare repository's worktrees share `<repo>.git`, which has no main worktree.
    if common.file_name() != Some(OsStr::new(".git")) || !is_dir(&common)? {
        return Ok(None);
    }
    let Some(main) = common.parent().map(Path::to_path_buf) else {
        return Ok(None);
    };
    if main == normalize(folder) {
        return Ok(None);
    }
    Ok(Some(LinkedWorktree {
        main,
        branch: branch(&git_dir).unwrap_or(None),
        git_dir,
    }))
}

/// The volume a folder is on (`st_dev`), `None` when it is gone: how the walk up tells a mount
/// point. A stand-in in tests.
pub type VolumeOf = fn(&Path) -> Result<Option<u64>, Unreadable>;

/// Where the walk up from a folder stops looking for its repository's root.
#[derive(Debug, Clone)]
pub struct Bounds {
    /// The home directory, with symlinks resolved: the walk never looks at it or above it, unless
    /// it starts there (a dotfiles repository at home would otherwise take every folder in it).
    pub home: Option<PathBuf>,
    /// How many folders up the walk goes at most ([`MAX_WALK_UP`]).
    pub max_depth: usize,
    /// How the walk tells which volume a folder is on; it never crosses onto another.
    pub volume_of: VolumeOf,
}

impl Bounds {
    /// Bounds at `home`, `max_depth` folders up, telling volumes apart by `st_dev`.
    #[must_use]
    pub fn new(home: Option<PathBuf>, max_depth: usize) -> Self {
        Self {
            home,
            max_depth,
            volume_of: device,
        }
    }

    /// The user's home directory and [`MAX_WALK_UP`]. The home directory is read once.
    #[must_use]
    pub fn from_env() -> Self {
        static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
        let home = HOME.get_or_init(|| {
            std::env::home_dir().map(|home| std::fs::canonicalize(&home).unwrap_or(home))
        });
        Self::new(home.clone(), MAX_WALK_UP)
    }
}

/// Where Home puts `folder` (module documentation), within the user's home directory and
/// [`MAX_WALK_UP`] ([`Bounds::from_env`]).
///
/// # Errors
///
/// As [`resolve_folder_within`].
pub fn resolve_folder(folder: &Path) -> Result<Resolution, Unreadable> {
    resolve_folder_within(folder, &Bounds::from_env())
}

/// Where Home puts `folder`: under its repository's main worktree when it is in a repository,
/// else on its own (module documentation). The walk up stays within `bounds`.
///
/// A relative folder is taken as written and never touches the disk (it would be resolved against
/// the app's own working directory). Whether an absolute folder exists is asked first, by the
/// same call that resolves its symlinks, so a folder that appears meanwhile (a volume mounting) is
/// read whole by the calls after it and never kept as a plain folder. It is asked again after the
/// walk, so a folder deleted meanwhile is never kept as one either. A missing folder is reported
/// as [`Resolution::missing`], placed by its path alone ([`claude_code_worktree`]).
///
/// # Errors
///
/// [`Unreadable`] when a file on the way could not be read for a reason other than its absence,
/// or when resolving the folder's symlinks failed for a reason other than the folder being gone.
pub fn resolve_folder_within(folder: &Path, bounds: &Bounds) -> Result<Resolution, Unreadable> {
    if !folder.is_absolute() {
        return Ok(as_written(folder, false));
    }
    let Some(canonical) = group_key(folder)? else {
        return gone(folder, bounds);
    };
    let resolution = match find_root(&canonical, bounds)? {
        // In no repository, or a malformed `.git` file: the folder stands for itself.
        None => Resolution {
            key: canonical,
            ..as_written(folder, false)
        },
        Some(Root::Main(root)) => Resolution {
            path: shown_root(folder, &canonical, &root),
            key: root,
            worktree: None,
            missing: false,
            repository: true,
        },
        Some(Root::Linked(root, linked)) => Resolution {
            key: group_key(&linked.main)?.unwrap_or_else(|| normalize(&linked.main)),
            path: linked.main,
            worktree: Some(Worktree {
                name: root
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                branch: linked.branch,
                git_dir: Some(linked.git_dir),
            }),
            missing: false,
            repository: true,
        },
    };
    // Deleted while it was walked: what the walk found says nothing about it.
    if group_key(folder)?.is_none() {
        return gone(folder, bounds);
    }
    Ok(resolution)
}

/// `folder` as written, in no repository.
fn as_written(folder: &Path, missing: bool) -> Resolution {
    Resolution {
        key: normalize(folder),
        path: folder.to_path_buf(),
        worktree: None,
        missing,
        repository: false,
    }
}

/// The answer for an absolute folder that does not exist: by its path, else as written.
fn gone(folder: &Path, bounds: &Bounds) -> Result<Resolution, Unreadable> {
    Ok(claude_code_worktree(folder, bounds)?.unwrap_or_else(|| as_written(folder, true)))
}

/// The nearest folder with a `.git`, from a folder up.
enum Root {
    /// The repository's main worktree (a `.git` directory), or a repository of its own (a
    /// submodule, a bare repository's worktree).
    Main(PathBuf),
    /// A linked worktree, at this folder.
    Linked(PathBuf, LinkedWorktree),
}

/// Walks up from `start` (absolute, symlinks resolved) to the nearest folder with a `.git`, as
/// git does, within `bounds` and on `start`'s volume. `None` when there is none, or when the
/// nearest is a `.git` file that is malformed or names a git directory that is gone: git stops
/// there and finds no repository.
fn find_root(start: &Path, bounds: &Bounds) -> Result<Option<Root>, Unreadable> {
    let Some(volume) = (bounds.volume_of)(start)? else {
        return Ok(None);
    };
    let mut dir = start;
    for depth in 0..=bounds.max_depth {
        match dot_git(dir)? {
            DotGit::Directory => return Ok(Some(Root::Main(dir.to_path_buf()))),
            DotGit::File => {
                let Some(git_dir) = git_file_target(dir)?.filter(|git_dir| {
                    // Unreadable reads as "there": the read after it says so for good.
                    is_dir(git_dir).unwrap_or(true)
                }) else {
                    return Ok(None);
                };
                return Ok(Some(match linked_through(dir, git_dir)? {
                    Some(linked) => Root::Linked(dir.to_path_buf(), linked),
                    None => Root::Main(dir.to_path_buf()),
                }));
            }
            DotGit::None => {}
        }
        let Some(parent) = dir.parent() else {
            break;
        };
        let at_home = |path: &Path| bounds.home.as_deref() == Some(path);
        if depth == bounds.max_depth || at_home(dir) || at_home(parent) {
            break;
        }
        // Another volume mounted here: git does not cross it either.
        if (bounds.volume_of)(parent)? != Some(volume) {
            break;
        }
        dir = parent;
    }
    Ok(None)
}

/// What `<dir>/.git` is. Its type is told by `stat`, so a FIFO is never opened.
enum DotGit {
    /// A git directory.
    Directory,
    /// A regular file, to read for `gitdir:`.
    File,
    /// Missing, or something git passes over (a FIFO, a socket, a directory that is not a git
    /// directory).
    None,
}

fn dot_git(dir: &Path) -> Result<DotGit, Unreadable> {
    let dot_git = dir.join(".git");
    match dot_git.metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(if is_git_directory(&dot_git)? {
            DotGit::Directory
        } else {
            DotGit::None
        }),
        Ok(metadata) if metadata.is_file() => Ok(DotGit::File),
        Ok(_) => Ok(DotGit::None),
        Err(error) if definitely_missing(&error) => Ok(DotGit::None),
        Err(_) => Err(Unreadable),
    }
}

/// Whether git takes `git_dir` for a git directory: `HEAD` names a ref under `refs/` or holds an
/// object id, and `objects` and `refs` are directories.
fn is_git_directory(git_dir: &Path) -> Result<bool, Unreadable> {
    let head = read_line(&git_dir.join("HEAD"))?;
    let valid_head = head.is_some_and(|head| match head.strip_prefix("ref:") {
        Some(target) => target.trim_start().starts_with("refs/"),
        None => matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit()),
    });
    Ok(valid_head && is_dir(&git_dir.join("objects"))? && is_dir(&git_dir.join("refs"))?)
}

/// The volume `path` is on; `None` when it is gone.
fn device(path: &Path) -> Result<Option<u64>, Unreadable> {
    match path.metadata() {
        Ok(metadata) => Ok(Some(metadata.dev())),
        Err(error) if definitely_missing(&error) => Ok(None),
        Err(_) => Err(Unreadable),
    }
}

/// The repository root `root` (a parent of `canonical`, the folder with symlinks resolved), as
/// `folder` was written: the folder with as many components taken off as lie between the root
/// and the folder, when the written path ends with them and that path leads to the root; else
/// the root itself. (Through a symlink to a folder inside the repository, taking components off
/// leads somewhere else.)
fn shown_root(folder: &Path, canonical: &Path, root: &Path) -> PathBuf {
    let written = normalize(folder);
    let Ok(below) = canonical.strip_prefix(root) else {
        return root.to_path_buf();
    };
    if !written.ends_with(below) {
        return root.to_path_buf();
    }
    let mut shown = written.as_path();
    for _ in below.components() {
        let Some(parent) = shown.parent() else {
            return root.to_path_buf();
        };
        shown = parent;
    }
    if group_key(shown).ok().flatten().as_deref() == Some(root) {
        shown.to_path_buf()
    } else {
        root.to_path_buf()
    }
}

/// Where a folder under a Claude Code worktree (`<repo>/.claude/worktrees/<name>`, at any depth)
/// that does not exist belongs by its path alone: to `<repo>`, as that resolves (it may itself
/// be in a worktree), with `<name>` as the worktree, reported as [`Resolution::missing`]. Only
/// for a deleted folder: a folder that exists is placed by the disk. The innermost such worktree
/// wins.
///
/// `None` for any other path, and when `<repo>` exists but is in no repository, or is the home
/// directory or above it: deleted worktrees of unrelated folders would otherwise share one card.
///
/// # Errors
///
/// [`Unreadable`] when `<repo>` could not be resolved now.
pub fn claude_code_worktree(
    folder: &Path,
    bounds: &Bounds,
) -> Result<Option<Resolution>, Unreadable> {
    let folder = normalize(folder);
    let parts: Vec<Component<'_>> = folder.components().collect();
    let Some(at) = parts.windows(3).rposition(|window| {
        window[0].as_os_str() == ".claude"
            && window[1].as_os_str() == "worktrees"
            && matches!(window[2], Component::Normal(_))
    }) else {
        return Ok(None);
    };
    let repo: PathBuf = parts[..at].iter().collect();
    if !repo.is_absolute() || repo.parent().is_none() {
        return Ok(None);
    }
    let name = parts[at + 2].as_os_str().to_string_lossy().into_owned();
    let repo = resolve_folder_within(&repo, bounds)?;
    // A repository, or gone too (a deleted repository keeps its card).
    if !repo.repository && !repo.missing {
        return Ok(None);
    }
    if bounds
        .home
        .as_deref()
        .is_some_and(|home| home.starts_with(&repo.key))
    {
        return Ok(None);
    }
    Ok(Some(Resolution {
        key: repo.key,
        path: repo.path,
        worktree: Some(Worktree {
            name,
            branch: None,
            git_dir: None,
        }),
        missing: true,
        repository: true,
    }))
}

/// An absolute folder with its symlinks resolved, or `None` when it does not exist. Any other
/// failure is [`Unreadable`], so it is tried again rather than kept.
fn group_key(folder: &Path) -> Result<Option<PathBuf>, Unreadable> {
    match std::fs::canonicalize(folder) {
        Ok(key) => Ok(Some(key)),
        Err(error) if definitely_missing(&error) => Ok(None),
        Err(_) => Err(Unreadable),
    }
}

/// The branch `HEAD` names in `git_dir` (`ref: refs/heads/<branch>`).
fn branch(git_dir: &Path) -> Result<Option<String>, Unreadable> {
    Ok(read_line(&git_dir.join("HEAD"))?.and_then(|head| branch_named(&head)))
}

/// The branch a `HEAD` line names; `None` when it is detached (or names something else).
fn branch_named(head: &str) -> Option<String> {
    let branch = head
        .strip_prefix("ref:")?
        .trim()
        .strip_prefix("refs/heads/")?;
    (!branch.is_empty()).then(|| branch.to_owned())
}

/// Whether `path` is a directory: `false` when it is missing or something else.
fn is_dir(path: &Path) -> Result<bool, Unreadable> {
    match path.metadata() {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) => definitely_missing(&error)
            .then_some(false)
            .ok_or(Unreadable),
    }
}

/// Whether a failed open or stat means the file is not there, for good, rather than unreadable
/// for now.
fn definitely_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// The first line of a small regular file, trimmed. `Ok(None)` when it is missing, not a regular
/// file (a directory, a FIFO), empty or not UTF-8.
///
/// The file is opened non-blocking, so opening a FIFO returns at once, and read only once
/// `fstat` says it is a regular file.
fn read_line(path: &Path) -> Result<Option<String>, Unreadable> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(non_blocking())
        .open(path)
    {
        Ok(file) => file,
        Err(error) if definitely_missing(&error) => return Ok(None),
        Err(_) => return Err(Unreadable),
    };
    if !file.metadata().map_err(|_| Unreadable)?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| Unreadable)?;
    Ok(String::from_utf8(bytes).ok().and_then(|text| {
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }))
}

/// `O_NONBLOCK`, as `OpenOptionsExt::custom_flags` takes it.
fn non_blocking() -> i32 {
    i32::try_from(rustix::fs::OFlags::NONBLOCK.bits()).expect("O_NONBLOCK fits in an i32")
}

/// `path` as written in a file under `base`: relative paths are relative to `base`. `None` when
/// empty.
fn resolve(base: &Path, path: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }
    let path = Path::new(path);
    Some(normalize(&if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }))
}

/// Removes `.` and folds `..` without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normal.pop() {
                    normal.push(component);
                }
            }
            _ => normal.push(component),
        }
    }
    normal
}

/// A folder's answer, as [`Memory`] keeps it: only answers that place a folder in a repository
/// are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// [`Resolution::key`].
    pub key: PathBuf,
    /// [`Resolution::path`].
    pub path: PathBuf,
    /// The worktree's name, when the folder was in a linked worktree.
    pub worktree: Option<String>,
    /// The branch checked out in that worktree, when `HEAD` named one, so a deleted worktree's
    /// rows keep their label.
    pub branch: Option<String>,
}

impl From<&Resolution> for Saved {
    fn from(resolution: &Resolution) -> Self {
        Self {
            key: resolution.key.clone(),
            path: resolution.path.clone(),
            worktree: resolution
                .worktree
                .as_ref()
                .map(|worktree| worktree.name.clone()),
            branch: resolution
                .worktree
                .as_ref()
                .and_then(|worktree| worktree.branch.clone()),
        }
    }
}

impl Saved {
    /// The answer to show for a folder that is gone.
    fn shown_missing(self) -> Resolution {
        Resolution {
            key: self.key,
            path: self.path,
            worktree: self.worktree.map(|name| Worktree {
                name,
                branch: self.branch,
                git_dir: None,
            }),
            missing: true,
            repository: true,
        }
    }
}

/// Where [`Worktrees`] keeps folders' definite answers across restarts, so a folder deleted since
/// (a worktree removed after its session) keeps its card. Only answers that place a folder in a
/// repository are kept. Called on resolver threads only, never on a caller's; a failure is the
/// implementation's to log, and reads as nothing saved.
///
/// A saved answer is what the disk said last: after a repository moves, the answer for a folder
/// deleted before the move still names the old location.
pub trait Memory: Send + Sync {
    /// The answer saved for `folder`, if any.
    fn recall(&self, folder: &Path) -> Option<Saved>;
    /// Saves `folder`'s answer, replacing any saved before.
    fn remember(&self, folder: &Path, saved: &Saved);
    /// Drops any answer saved for `folder`.
    fn forget(&self, folder: &Path);
}

impl<T: Memory + ?Sized> Memory for Arc<T> {
    fn recall(&self, folder: &Path) -> Option<Saved> {
        (**self).recall(folder)
    }

    fn remember(&self, folder: &Path, saved: &Saved) {
        (**self).remember(folder, saved);
    }

    fn forget(&self, folder: &Path) {
        (**self).forget(folder);
    }
}

/// What is known about a folder.
#[derive(Debug, Clone)]
enum Entry {
    /// A definite answer.
    Known(Resolution),
    /// No definite answer yet, tried again from `due`: the folder could not be read
    /// ([`RETRY_AFTER`]), or it does not exist, perhaps on a volume not mounted yet
    /// ([`MISSING_RETRY_AFTER`]). `meanwhile` is what lookups return until then: a missing folder
    /// as written, or nothing.
    Waiting {
        due: Instant,
        meanwhile: Option<Resolution>,
    },
}

impl Entry {
    /// When the folder is due to be tried again, if it is waiting.
    const fn due(&self) -> Option<Instant> {
        match self {
            Self::Known(_) => None,
            Self::Waiting { due, .. } => Some(*due),
        }
    }

    /// What a lookup returns.
    const fn shown(&self) -> Option<&Resolution> {
        match self {
            Self::Known(resolution) => Some(resolution),
            Self::Waiting { meanwhile, .. } => meanwhile.as_ref(),
        }
    }
}

/// What [`Worktrees::look`] knows about a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// Not looked at yet: queued, or being resolved for the first time.
    Pending,
    /// Looked at, but it could not be read; it is tried again later.
    Unreadable,
    /// The answer, or what is shown meanwhile for a folder that is gone.
    Answer(Resolution),
}

/// Called with a folder whose answer changed.
type Notify = Box<dyn Fn(&Path) + Send + Sync>;

/// How a folder is resolved: [`resolve_folder`], or a stand-in in tests.
pub type Resolver = fn(&Path) -> Result<Resolution, Unreadable>;

/// How long a resolver thread may spend on a folder it reads for the first time (a slow or stuck
/// mount) before [`Worktrees::look`] reports it [`Look::Unreadable`]. It is reported as changed
/// then, by a timer thread of its own (so even when every resolver thread is stuck), and whoever
/// waits on it can pass it over; its answer still arrives later.
///
/// It counts from when a resolver thread starts on the folder, never from when it was queued: a
/// folder queued behind stuck threads has not been looked at, so it stays [`Look::Pending`] until
/// a thread frees up and reads it. A few dead mounts therefore never make a healthy folder read
/// as unreadable.
///
/// The trade-off: while [`RESOLVER_THREADS`] dead mounts hold every thread, no queued folder is
/// read at all, so every Claude Desktop session that waits on one stays on its own project
/// folder's card (and every folder not resolved yet shows no card) until a mount answers. A
/// session never lands on a card it would not land on after a restart.
pub const SLOW_AFTER: Duration = Duration::from_secs(10);

/// How many folders are resolved at once. A folder on a stuck mount holds one thread until the
/// mount answers; the others keep resolving the rest.
pub const RESOLVER_THREADS: usize = 3;

#[derive(Default)]
struct State {
    entries: HashMap<PathBuf, Entry>,
    /// Folders queued or being resolved, each at most once. `true` when it was asked for again
    /// while being resolved, so it is queued once more when that finishes.
    pending: HashMap<PathBuf, bool>,
    /// The earliest instant a waiting folder is due, so busy threads still retry on time.
    next_retry: Option<Instant>,
    /// Folders a resolver thread is reading for the first time, since the instant given; `true`
    /// once they were reported as overdue ([`SLOW_AFTER`]).
    started: HashMap<PathBuf, (Instant, bool)>,
    /// [`SLOW_AFTER`], or another wait in tests.
    slow_after: Option<Duration>,
}

impl State {
    fn slow_after(&self) -> Duration {
        self.slow_after.unwrap_or(SLOW_AFTER)
    }
}

struct Shared {
    state: Mutex<State>,
    notify: OnceLock<Notify>,
    retry_after: Duration,
    missing_retry_after: Duration,
    resolve: Resolver,
    memory: Option<Box<dyn Memory>>,
    /// Wakes the overdue timer ([`overdue_timer`]) when a folder starts or the wait changes, so
    /// it sleeps until the earliest deadline. Holds at most one wake-up: one is enough.
    wake: Option<SyncSender<()>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Every write is one insert or remove, so the state is consistent after any panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes the overdue timer; never waits.
    fn wake_timer(&self) {
        if let Some(wake) = &self.wake {
            // Full: a wake-up is already waiting. Disconnected: the timer has stopped.
            let _: Result<(), TrySendError<()>> = wake.try_send(());
        }
    }
}

/// Resolves project folders ([`resolve_folder`]) on threads of their own and keeps the answers.
///
/// Callers never wait on the disk: [`Self::get`] returns what is known and queues a folder it has
/// not resolved yet, and [`Self::refresh`] queues a branch re-read. When an answer arrives or
/// changes, a resolver thread calls the [`Self::on_change`] callback, so the app can send the
/// affected sessions again.
///
/// - [`RESOLVER_THREADS`] threads share the queue, and a folder is queued or in flight at most
///   once: a folder on a stuck mount holds one thread, never more, and the rest go on.
/// - A folder that holds its thread longer than [`SLOW_AFTER`] the first time it is read reads as
///   unreadable and is reported once, by a timer thread that never reads the disk, so it is
///   reported on time even while every resolver thread is stuck.
/// - A folder is only ever written by the one thread working on it, so an older answer can never
///   replace a newer one.
/// - Definite answers are kept until the app restarts. A folder that could not be read is tried
///   again [`RETRY_AFTER`] later, and one that does not exist (perhaps on a volume not mounted
///   yet) [`MISSING_RETRY_AFTER`] later, by the resolver threads themselves, without waiting for
///   a caller to ask.
/// - With a [`Memory`] ([`Self::start_remembering`]), definite answers that place an absolute
///   folder in a repository are saved too (and a saved one is dropped when the folder is found in
///   none). A folder that does not exist, or cannot be read now, shows its saved answer
///   when that places it in a repository, ahead of what its path alone says; a definite answer
///   from the disk replaces the saved one.
pub struct Worktrees {
    shared: Arc<Shared>,
    /// `None` for [`Self::inert`].
    queue: Option<Sender<PathBuf>>,
    /// The resolver threads hold it weakly and stop within a tick of this value being dropped;
    /// the overdue timer is woken then, and stops at once.
    alive: Arc<()>,
}

impl std::fmt::Debug for Worktrees {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Worktrees")
            .field("inert", &self.queue.is_none())
            .finish_non_exhaustive()
    }
}

impl Default for Worktrees {
    /// [`Self::inert`].
    fn default() -> Self {
        Self::inert()
    }
}

impl Drop for Worktrees {
    fn drop(&mut self) {
        // Ends the threads' liveness token now (the field would only go after this), then wakes
        // the overdue timer so it sees that at once; resolver threads stop within a tick, or
        // once a stuck read returns.
        drop(std::mem::take(&mut self.alive));
        self.shared.wake_timer();
    }
}

impl Worktrees {
    /// Starts the resolver threads.
    #[must_use]
    pub fn start() -> Self {
        Self::start_with(resolve_folder, RETRY_AFTER)
    }

    /// [`Self::start`], saving definite answers in `memory` and falling back on them (see above).
    #[must_use]
    pub fn start_remembering(memory: impl Memory + 'static) -> Self {
        Self::start_with_memory(resolve_folder, RETRY_AFTER, Some(Box::new(memory)))
    }

    /// Resolves nothing and never touches the disk: every folder stays unknown.
    #[must_use]
    pub fn inert() -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::default(),
                notify: OnceLock::new(),
                retry_after: RETRY_AFTER,
                missing_retry_after: MISSING_RETRY_AFTER,
                resolve: resolve_folder,
                memory: None,
                wake: None,
            }),
            queue: None,
            alive: Arc::new(()),
        }
    }

    /// [`Self::start`] with another resolver and retry delay (a missing folder waits ten times as
    /// long). For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn start_with(resolve: Resolver, retry_after: Duration) -> Self {
        Self::start_with_memory(resolve, retry_after, None)
    }

    /// [`Self::start_with`], with a [`Memory`]. For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn start_with_memory(
        resolve: Resolver,
        retry_after: Duration,
        memory: Option<Box<dyn Memory>>,
    ) -> Self {
        let (wake, woken) = mpsc::sync_channel::<()>(1);
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            notify: OnceLock::new(),
            retry_after,
            missing_retry_after: missing_retry_after(retry_after),
            resolve,
            memory,
            wake: Some(wake),
        });
        let (sender, receiver) = mpsc::channel::<PathBuf>();
        let receiver = Arc::new(Mutex::new(receiver));
        let alive = Arc::new(());
        // Idle threads wake this often to retry unreadable folders that came due, and every
        // thread checks this often whether to stop.
        let tick = retry_after.clamp(Duration::from_millis(10), Duration::from_secs(5));
        {
            // Weak: the timer holds the shared state only while it reports, so once every
            // owner is gone its wake channel disconnects.
            let timer = Arc::downgrade(&shared);
            let alive = Arc::downgrade(&alive);
            std::thread::Builder::new()
                .name("nakama-worktrees-overdue".to_owned())
                .spawn(move || overdue_timer(&timer, &woken, tick, &alive))
                .expect("spawn the worktree overdue timer");
        }
        for index in 0..RESOLVER_THREADS {
            let worker = Arc::clone(&shared);
            let receiver = Arc::clone(&receiver);
            let retry = sender.clone();
            let alive = Arc::downgrade(&alive);
            std::thread::Builder::new()
                .name(format!("nakama-worktrees-{index}"))
                .spawn(move || resolver_thread(&worker, &receiver, &retry, tick, &alive))
                .expect("spawn a worktree resolver thread");
        }
        Self {
            shared,
            queue: Some(sender),
            alive,
        }
    }

    /// Sets how long a resolver thread may spend on a folder it reads for the first time before
    /// the folder reads as unreadable, in place of [`SLOW_AFTER`]. For tests.
    #[doc(hidden)]
    pub fn set_slow_after(&self, slow_after: Duration) {
        self.shared.lock().slow_after = Some(slow_after);
        self.shared.wake_timer();
    }

    /// Sets what to call with a folder whose answer arrived or changed: on a resolver thread, or
    /// on the overdue timer's thread when a folder's first read becomes overdue ([`SLOW_AFTER`]).
    /// It must return quickly. Only the first call has an effect.
    pub fn on_change(&self, notify: impl Fn(&Path) + Send + Sync + 'static) {
        let _ = self.shared.notify.set(Box::new(notify));
    }

    /// What is known about `folder`, without waiting: a missing folder comes back as written
    /// ([`Resolution::missing`]) while it waits to be looked at again. A folder not resolved yet
    /// (or due for a retry) is queued, and `None` returned until its answer arrives.
    #[must_use]
    pub fn get(&self, folder: &Path) -> Option<Resolution> {
        match self.look(folder) {
            Look::Answer(resolution) => Some(resolution),
            Look::Pending | Look::Unreadable => None,
        }
    }

    /// [`Self::get`], telling a folder not looked at yet from one that could not be read. A
    /// folder whose first read has held its resolver thread for [`SLOW_AFTER`] (a stuck mount)
    /// is reported unreadable from then on, until its answer arrives. A folder still queued, not
    /// read yet, is [`Look::Pending`] however long it waits.
    #[must_use]
    pub fn look(&self, folder: &Path) -> Look {
        let (look, due) = {
            let state = self.shared.lock();
            match state.entries.get(folder) {
                Some(Entry::Known(resolution)) => return Look::Answer(resolution.clone()),
                Some(Entry::Waiting { due, meanwhile }) => (
                    meanwhile.clone().map_or(Look::Unreadable, Look::Answer),
                    Instant::now() >= *due,
                ),
                None => {
                    let overdue = state
                        .started
                        .get(folder)
                        .is_some_and(|(at, _)| at.elapsed() >= state.slow_after());
                    (
                        if overdue {
                            Look::Unreadable
                        } else {
                            Look::Pending
                        },
                        true,
                    )
                }
            }
        };
        if due && let Some(queue) = &self.queue {
            enqueue(&self.shared, queue, folder);
        }
        look
    }

    /// Queues `folder` so its branch is read again (a worktree can switch branches), or so it is
    /// resolved if it is not known yet. Never waits.
    pub fn refresh(&self, folder: &Path) {
        let wanted = match self.shared.lock().entries.get(folder) {
            Some(Entry::Known(resolution)) => resolution.worktree.is_some(),
            Some(Entry::Waiting { due, .. }) => Instant::now() >= *due,
            None => true,
        };
        if wanted && let Some(queue) = &self.queue {
            enqueue(&self.shared, queue, folder);
        }
    }
}

/// Queues `folder` unless it is queued or in flight already; then it is only marked to be done
/// once more when the current run ends.
fn enqueue(shared: &Shared, queue: &Sender<PathBuf>, folder: &Path) {
    {
        let mut state = shared.lock();
        if let Some(again) = state.pending.get_mut(folder) {
            *again = true;
            return;
        }
        state.pending.insert(folder.to_path_buf(), false);
    }
    if queue.send(folder.to_path_buf()).is_err() {
        shared.lock().pending.remove(folder);
    }
}

/// One resolver thread: takes folders off the shared queue, and after each one, or when the
/// earliest retry comes due, queues the waiting folders whose retry came due, so a busy queue
/// never holds retries back. Ends once `alive`'s [`Worktrees`] is dropped (checked at least every
/// `tick`).
///
/// Every thread can be held by a folder on a dead mount (three such folders take the whole pool);
/// later folders then wait, [`Look::Pending`], until one answers. There is no per-mount limit.
fn resolver_thread(
    shared: &Shared,
    receiver: &Mutex<mpsc::Receiver<PathBuf>>,
    retry: &Sender<PathBuf>,
    tick: Duration,
    alive: &std::sync::Weak<()>,
) {
    while alive.strong_count() > 0 {
        let timeout = shared
            .lock()
            .next_retry
            .map(|due| due.saturating_duration_since(Instant::now()))
            .map_or(tick, |until| until.min(tick));
        let next = receiver
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv_timeout(timeout);
        match next {
            Ok(folder) => {
                // Read for the first time: the overdue wait (SLOW_AFTER) starts now, not when
                // the folder was queued.
                let first = {
                    let mut state = shared.lock();
                    let first = !state.entries.contains_key(&folder);
                    if first {
                        state
                            .started
                            .insert(folder.clone(), (Instant::now(), false));
                    }
                    first
                };
                if first {
                    shared.wake_timer();
                }
                work(shared, &folder);
                let again = {
                    let mut state = shared.lock();
                    state.started.remove(&folder);
                    state.pending.remove(&folder) == Some(true)
                };
                if again {
                    enqueue(shared, retry, &folder);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        for folder in due_retries(shared) {
            enqueue(shared, retry, &folder);
        }
    }
}

/// The overdue timer: reports each folder whose first read has held its resolver thread for
/// [`SLOW_AFTER`], once, when that time comes. It runs on a thread of its own and never reads the
/// disk, so a report never waits for a resolver thread to come free. It sleeps until the
/// earliest deadline, or until a folder starts or the wait changes (`woken`), and checks at least
/// every `tick` whether to stop. Dropping [`Worktrees`] wakes it, and it stops at once.
fn overdue_timer(
    shared: &std::sync::Weak<Shared>,
    woken: &mpsc::Receiver<()>,
    tick: Duration,
    alive: &std::sync::Weak<()>,
) {
    while alive.strong_count() > 0 {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        for folder in overdue(&shared) {
            if let Some(notify) = shared.notify.get() {
                notify(&folder);
            }
        }
        let timeout = {
            let state = shared.lock();
            let slow_after = state.slow_after();
            state
                .started
                .values()
                .filter(|(_, reported)| !reported)
                .map(|(at, _)| (*at + slow_after).saturating_duration_since(Instant::now()))
                .fold(tick, Duration::min)
        };
        // Not held while asleep, so the shared state (and the wake sender in it) can go.
        drop(shared);
        match woken.recv_timeout(timeout) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The folders whose first read became overdue ([`SLOW_AFTER`]) since the last call: each is
/// reported once, so whoever waits on it looks again and passes it over.
fn overdue(shared: &Shared) -> Vec<PathBuf> {
    let mut state = shared.lock();
    let slow_after = state.slow_after();
    let mut overdue = Vec::new();
    for (folder, (at, reported)) in &mut state.started {
        if !*reported && at.elapsed() >= slow_after {
            *reported = true;
            overdue.push(folder.clone());
        }
    }
    overdue
}

/// The waiting folders whose retry came due, when the earliest one has; moves the next retry on
/// to the earliest that has not.
fn due_retries(shared: &Shared) -> Vec<PathBuf> {
    let now = Instant::now();
    let mut state = shared.lock();
    if state.next_retry.is_none_or(|due| due > now) {
        return Vec::new();
    }
    let mut due = Vec::new();
    let mut next = None;
    for (folder, entry) in &state.entries {
        // Already queued or in flight: its run sets the next retry.
        if state.pending.contains_key(folder) {
            continue;
        }
        match entry.due() {
            Some(at) if at <= now => due.push(folder.clone()),
            Some(at) => next = Some(next.map_or(at, |next: Instant| next.min(at))),
            None => {}
        }
    }
    state.next_retry = next;
    due
}

/// Handles one queued folder: re-reads a known worktree's branch, or resolves an unknown folder,
/// then stores the answer and reports a change.
fn work(shared: &Shared, folder: &Path) {
    let previous = shared.lock().entries.get(folder).cloned();
    let next = match &previous {
        Some(Entry::Known(resolution)) => {
            let Some(git_dir) = resolution
                .worktree
                .as_ref()
                .and_then(|worktree| worktree.git_dir.as_ref())
            else {
                return;
            };
            // A `HEAD` that cannot be read now keeps the branch shown, and so does one that is gone
            // or empty (the worktree being removed, even while this runs): only a `HEAD` holding
            // an object id is a switch to a detached one. The label saved for a deleted worktree
            // stays.
            let Ok(Some(head)) = read_line(&git_dir.join("HEAD")) else {
                return;
            };
            let branch = branch_named(&head);
            let mut updated = resolution.clone();
            if let Some(worktree) = &mut updated.worktree {
                worktree.branch = branch;
            }
            Entry::Known(updated)
        }
        Some(Entry::Waiting { .. }) | None => match (shared.resolve)(folder) {
            // A folder that does not exist may be on a volume not mounted yet, or deleted: shown
            // by its saved answer, else by its path, and looked at again later rather than kept.
            Ok(resolution) if resolution.missing => Entry::Waiting {
                due: Instant::now() + shared.missing_retry_after,
                meanwhile: Some(saved(shared, folder).unwrap_or(resolution)),
            },
            Ok(resolution) => Entry::Known(resolution),
            // Unreadable for now: whatever was shown stays shown, else the saved answer.
            Err(Unreadable) => Entry::Waiting {
                due: Instant::now() + shared.retry_after,
                meanwhile: previous
                    .as_ref()
                    .and_then(Entry::shown)
                    .cloned()
                    .or_else(|| saved(shared, folder)),
            },
        },
    };
    // A first read always changes what `look` says (no longer pending), even when it found the
    // folder unreadable with nothing to show: whoever waits on it is told.
    let changed = previous.is_none() || previous.as_ref().and_then(Entry::shown) != next.shown();
    // A new definite answer, or a branch switch: saved before it is shown.
    if let Entry::Known(resolution) = &next
        && (changed || !matches!(previous, Some(Entry::Known(_))))
    {
        remember(shared, folder, resolution);
    }
    {
        let mut state = shared.lock();
        if let Some(due) = next.due() {
            state.next_retry = Some(state.next_retry.map_or(due, |next| next.min(due)));
        }
        state.entries.insert(folder.to_path_buf(), next);
    }
    if changed && let Some(notify) = shared.notify.get() {
        notify(folder);
    }
}

/// The saved answer for `folder`, which places it in a repository.
fn saved(shared: &Shared, folder: &Path) -> Option<Resolution> {
    shared
        .memory
        .as_ref()?
        .recall(folder)
        .map(Saved::shown_missing)
}

/// Saves a definite answer for an absolute folder in a repository, unless the same one is saved
/// already; drops the saved answer of a folder that is in none. A missing folder's answer is never
/// definite, so never saved.
fn remember(shared: &Shared, folder: &Path, resolution: &Resolution) {
    let Some(memory) = &shared.memory else {
        return;
    };
    if !folder.is_absolute() || resolution.missing {
        return;
    }
    let saved = memory.recall(folder);
    if resolution.repository {
        let answer = Saved::from(resolution);
        if saved.as_ref() != Some(&answer) {
            memory.remember(folder, &answer);
        }
    } else if saved.is_some() {
        memory.forget(folder);
    }
}

#[cfg(test)]
mod tests;
