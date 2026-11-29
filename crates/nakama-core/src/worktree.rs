//! Which repository a project folder belongs to, for grouping on Home (PRD 07 FR-5).
//!
//! A linked git worktree (`git worktree add ../app-feature`, or a Claude Code worktree under
//! `<repo>/.claude/worktrees/<name>`) is its own folder, but it belongs to its repository's main
//! worktree. [`linked_worktree`] tells them apart by reading a few small files, without running
//! `git`:
//!
//! 1. `<folder>/.git` is a *file* holding `gitdir: <path>`, the worktree's own git directory.
//! 2. `<path>/commondir` names the git directory it shares with the main worktree.
//! 3. That common directory is a `.git` directory, and its parent is the main worktree.
//!
//! Anything else is not a linked worktree, and the folder stands for itself: no `.git` (a plain
//! folder), a `.git` directory (a main worktree), a `.git` file whose git directory has no
//! `commondir` (a submodule, whose `.git` points into `.git/modules/`, or a repository made with
//! `--separate-git-dir`), a common directory not named `.git` (a bare repository, or the worktrees
//! of a `--separate-git-dir` repository, which therefore each keep their own card), and a missing
//! or malformed file. These files are the user's own, and what they say only decides which card a
//! session shows on and the label on its row: nothing in them is ever run.
//!
//! Every file is opened non-blocking and read only if it is a regular file, so a FIFO cannot hang
//! the read. A slow or stuck mount still can, so resolution never runs on a caller's thread:
//! [`Worktrees`] resolves folders on a thread of its own and tells the app when an answer changes.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The longest a `.git`, `commondir` or `HEAD` file is read: each holds one short line.
const MAX_FILE_BYTES: u64 = 4096;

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
    /// What sessions are grouped by: the main worktree, or the folder itself, with symlinks
    /// resolved (`fs::canonicalize`; the path as written when that fails), so one repository
    /// reached through two paths is one card.
    pub key: PathBuf,
    /// The same folder as written, to show: the main worktree as the worktree's git files name
    /// it, or the folder as the agent reported it.
    pub path: PathBuf,
    /// Set when the folder is a linked worktree.
    pub worktree: Option<Worktree>,
    /// The folder does not exist (yet): perhaps on a volume not mounted. `key` and `path` are the
    /// folder as written, and the folder is looked at again later.
    pub missing: bool,
}

/// A linked worktree, to tell its sessions apart from the rest of the repository's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The worktree folder's own name, such as `app-feature`.
    pub name: String,
    /// The branch checked out in it, when `HEAD` names one.
    pub branch: Option<String>,
    git_dir: PathBuf,
}

/// Whether `folder` is a linked git worktree, and of which main worktree (module documentation).
/// Reads at most four small files and never runs `git`. `Ok(None)` is a definite "no"; a read that
/// failed for a reason that may pass is [`Unreadable`].
///
/// # Errors
///
/// [`Unreadable`] when a file could not be read for a reason other than its absence.
pub fn linked_worktree(folder: &Path) -> Result<Option<LinkedWorktree>, Unreadable> {
    if !folder.is_absolute() {
        return Ok(None);
    }
    let Some(line) = read_line(&folder.join(".git"))? else {
        return Ok(None);
    };
    let Some(git_dir) = line
        .strip_prefix("gitdir:")
        .and_then(|path| resolve(folder, path.trim()))
    else {
        return Ok(None);
    };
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

/// Where Home puts `folder`: under its main worktree when it is a linked worktree, else on its own.
///
/// # Errors
///
/// Where Home puts `folder`: under its main worktree when it is a linked worktree, else on its own.
///
/// A relative folder is taken as written and never touches the disk (it would be resolved against
/// the app's own working directory). Whether an absolute folder exists is asked first, by the
/// same call that resolves its symlinks, so a folder that appears meanwhile (a volume mounting) is
/// read whole by the calls after it and never kept as a plain folder: a missing folder is reported
/// as [`Resolution::missing`].
///
/// # Errors
///
/// [`Unreadable`] when [`linked_worktree`] could not tell, or when resolving the folder's
/// symlinks failed for a reason other than the folder being gone.
pub fn resolve_folder(folder: &Path) -> Result<Resolution, Unreadable> {
    let as_written = |missing| Resolution {
        key: normalize(folder),
        path: folder.to_path_buf(),
        worktree: None,
        missing,
    };
    if !folder.is_absolute() {
        return Ok(as_written(false));
    }
    let Some(own_key) = group_key(folder)? else {
        return Ok(as_written(true));
    };
    let Some(linked) = linked_worktree(folder)? else {
        return Ok(Resolution {
            key: own_key,
            ..as_written(false)
        });
    };
    let key = group_key(&linked.main)?.unwrap_or_else(|| normalize(&linked.main));
    Ok(Resolution {
        key,
        path: linked.main,
        worktree: Some(Worktree {
            name: folder
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            branch: linked.branch,
            git_dir: linked.git_dir,
        }),
        missing: false,
    })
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
    Ok(read_line(&git_dir.join("HEAD"))?.and_then(|head| {
        let branch = head
            .strip_prefix("ref:")?
            .trim()
            .strip_prefix("refs/heads/")?;
        (!branch.is_empty()).then(|| branch.to_owned())
    }))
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

/// Called with a folder whose answer changed.
type Notify = Box<dyn Fn(&Path) + Send + Sync>;

/// How a folder is resolved: [`resolve_folder`], or a stand-in in tests.
pub type Resolver = fn(&Path) -> Result<Resolution, Unreadable>;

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
}

struct Shared {
    state: Mutex<State>,
    notify: OnceLock<Notify>,
    retry_after: Duration,
    missing_retry_after: Duration,
    resolve: Resolver,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Every write is one insert or remove, so the state is consistent after any panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
/// - A folder is only ever written by the one thread working on it, so an older answer can never
///   replace a newer one.
/// - Definite answers are kept until the app restarts. A folder that could not be read is tried
///   again [`RETRY_AFTER`] later, and one that does not exist (perhaps on a volume not mounted
///   yet) [`MISSING_RETRY_AFTER`] later, by the resolver threads themselves, without waiting for
///   a caller to ask.
pub struct Worktrees {
    shared: Arc<Shared>,
    /// `None` for [`Self::inert`].
    queue: Option<Sender<PathBuf>>,
    /// The resolver threads hold it weakly and stop within a tick of this value being dropped.
    _alive: Arc<()>,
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

impl Worktrees {
    /// Starts the resolver threads.
    #[must_use]
    pub fn start() -> Self {
        Self::start_with(resolve_folder, RETRY_AFTER)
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
            }),
            queue: None,
            _alive: Arc::new(()),
        }
    }

    /// [`Self::start`] with another resolver and retry delay (a missing folder waits ten times as
    /// long). For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn start_with(resolve: Resolver, retry_after: Duration) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            notify: OnceLock::new(),
            retry_after,
            missing_retry_after: missing_retry_after(retry_after),
            resolve,
        });
        let (sender, receiver) = mpsc::channel::<PathBuf>();
        let receiver = Arc::new(Mutex::new(receiver));
        let alive = Arc::new(());
        // Idle threads wake this often to retry unreadable folders that came due.
        let tick = retry_after.clamp(Duration::from_millis(10), Duration::from_secs(5));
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
            _alive: alive,
        }
    }

    /// Sets what to call, on a resolver thread, with a folder whose answer arrived or changed.
    /// Only the first call has an effect.
    pub fn on_change(&self, notify: impl Fn(&Path) + Send + Sync + 'static) {
        let _ = self.shared.notify.set(Box::new(notify));
    }

    /// What is known about `folder`, without waiting: a missing folder comes back as written
    /// ([`Resolution::missing`]) while it waits to be looked at again. A folder not resolved yet
    /// (or due for a retry) is queued, and `None` returned until its answer arrives.
    #[must_use]
    pub fn get(&self, folder: &Path) -> Option<Resolution> {
        let (shown, due) = {
            let state = self.shared.lock();
            match state.entries.get(folder) {
                Some(Entry::Known(resolution)) => return Some(resolution.clone()),
                Some(entry @ Entry::Waiting { due, .. }) => {
                    (entry.shown().cloned(), Instant::now() >= *due)
                }
                None => (None, true),
            }
        };
        if due && let Some(queue) = &self.queue {
            enqueue(&self.shared, queue, folder);
        }
        shown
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
/// later folders then wait until one answers. There is no per-mount limit.
fn resolver_thread(
    shared: &Shared,
    receiver: &Mutex<mpsc::Receiver<PathBuf>>,
    retry: &Sender<PathBuf>,
    tick: Duration,
    alive: &std::sync::Weak<()>,
) {
    while alive.strong_count() > 0 {
        let timeout = shared.lock().next_retry.map_or(tick, |due| {
            due.saturating_duration_since(Instant::now()).min(tick)
        });
        let next = receiver
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv_timeout(timeout);
        match next {
            Ok(folder) => {
                work(shared, &folder);
                let again = shared.lock().pending.remove(&folder) == Some(true);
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
            let Some(worktree) = &resolution.worktree else {
                return;
            };
            // A branch that cannot be read now keeps the one shown.
            let Ok(branch) = branch(&worktree.git_dir) else {
                return;
            };
            let mut updated = resolution.clone();
            if let Some(worktree) = &mut updated.worktree {
                worktree.branch = branch;
            }
            Entry::Known(updated)
        }
        Some(Entry::Waiting { .. }) | None => match (shared.resolve)(folder) {
            // A folder that does not exist may be on a volume not mounted yet: shown as written,
            // and looked at again later rather than kept.
            Ok(resolution) if resolution.missing => Entry::Waiting {
                due: Instant::now() + shared.missing_retry_after,
                meanwhile: Some(resolution),
            },
            Ok(resolution) => Entry::Known(resolution),
            // Unreadable for now: whatever was shown stays shown.
            Err(Unreadable) => Entry::Waiting {
                due: Instant::now() + shared.retry_after,
                meanwhile: previous.as_ref().and_then(Entry::shown).cloned(),
            },
        },
    };
    let changed = previous.as_ref().and_then(Entry::shown) != next.shown();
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

#[cfg(test)]
mod tests;
