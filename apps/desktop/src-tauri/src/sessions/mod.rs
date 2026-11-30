//! Sessions for the webview (ING-4, PRD 03 FR-19): the summary type the UI consumes, the typed
//! `list_sessions` and `get_session` commands, and the `sessions_changed` event.
//!
//! # Threading
//!
//! The ingest server's store thread owns the only writing connection; the store is `Send` but not
//! `Sync`, and every call blocks. The commands never touch it. They read through a
//! [`SessionReader`]: a second connection to the same database, opened once at startup. The
//! database is in WAL mode, so a read never waits for the writer and the writer never waits for a
//! read, and each read sees one consistent snapshot of committed transactions. The reader's
//! connection sits behind a mutex (commands run concurrently) and every read runs on Tauri's
//! blocking pool, so neither the main thread nor an async worker blocks on SQLite.
//!
//! # Events
//!
//! After each committed batch, the ingest server hands the changed sessions to [`changes`]'s
//! callback on its store thread. The callback only queues them. A task on the async runtime
//! merges the queue and emits [`SessionsChanged`] through [`coalesce::run`]: the first change after
//! a quiet spell goes out at once, then at most one event per [`coalesce::INTERVAL`], and the last
//! change always goes out. Each event carries the newest summary of every session that changed
//! since the previous one, so the UI updates without listing again.
//!
//! # Retention
//!
//! When retention (ING-6) deletes sessions, the ingest server hands their keys to [`changes`]'s
//! second callback, on its store thread, in order with the commits. The callback forgets where
//! they were placed, tells the change task to forget them and send [`SessionsRemoved`], and
//! queues a [`reconcile`] of the folder database on the async runtime.

pub mod coalesce;

use coalesce::Change;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use nakama_core::reducer::{OrderKey, SessionFacts, SessionState, Status};
use nakama_core::store::{FolderMemory, Store, StoreError};
use nakama_core::worktree::{Look, Resolution, Worktrees};
use nakama_schema::{AttentionRequest, EventKind, ReportingTool, SessionKey, Timestamp};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri::async_runtime;
use tokio::sync::mpsc;

/// A session's status (spec: Data model and schema › Session status). Unread (PRD 03 FR-18b) is
/// a presentation state layered on Idle, not a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// Turn finished, nothing blocked.
    Idle,
    /// Mid-turn.
    Working,
    /// Blocked on the user: a permission or a question.
    NeedsYou,
    /// Closed, or its process is gone.
    Ended,
}

impl From<Status> for SessionStatus {
    fn from(status: Status) -> Self {
        match status {
            Status::Idle => Self::Idle,
            Status::Working => Self::Working,
            Status::NeedsYou => Self::NeedsYou,
            Status::Ended => Self::Ended,
        }
    }
}

/// The tool call a session is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RunningTool {
    /// The tool's name, such as `Bash`.
    pub tool_name: String,
    /// A one-line summary of the call (the first line of a command, a file path).
    pub summary: Option<String>,
    /// When the call started, in microseconds since 1970.
    pub since: Timestamp,
}

/// Why a session needs the user, and since when (PRD 03 FR-13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Attention {
    /// The permission (tool and summary) or question (with options) the session waits on.
    pub request: AttentionRequest,
    /// When the session started waiting, in microseconds since 1970.
    pub since: Timestamp,
}

/// Where Home puts a session, as the backend resolved its project folder (`project_dir`, else
/// `start_cwd`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ProjectLocation {
    /// What Home groups sessions by: the repository's main worktree when the folder is a linked
    /// git worktree, else the folder, with symlinks resolved so one repository reached through
    /// two paths is one card.
    pub key: String,
    /// The same folder as written, for the card: the main worktree as git names it, or the
    /// project folder as the agent reported it.
    pub path: String,
    /// Set when the project folder is a linked git worktree.
    pub worktree: Option<Worktree>,
}

/// A linked git worktree, so its sessions can be told apart from the rest of the repository's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Worktree {
    /// The worktree folder's own name, such as `app-feature`.
    pub name: String,
    /// The branch checked out in it, when `HEAD` names one.
    pub branch: Option<String>,
}

/// The error marker a failed turn leaves on an Idle session (PRD 03 FR-11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct TurnError {
    /// The error, as the agent reported it.
    pub message: Option<String>,
    /// When the turn failed, in microseconds since 1970.
    pub at: Timestamp,
}

/// One session as the UI shows it in lists: its status and the facts a row needs. Built from the
/// reducer's state; every timestamp is in microseconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SessionSummary {
    /// Identifies the session: the integration it reports through and the id that one assigned.
    pub key: SessionKey,
    /// The session's status.
    pub status: SessionStatus,
    /// When the status last changed.
    pub status_since: Timestamp,
    /// The session's title: the custom title the agent reported (Claude Code's `--name` or
    /// `/rename`), else the host app's title (Claude Desktop's), else the title the starting
    /// session gave it. `null` when there is none; Home then shows the latest prompt.
    pub title: Option<String>,
    /// The working directory as of the newest event. It follows the shell (`cd`), so it is not
    /// what Home groups by.
    pub cwd: Option<String>,
    /// The project folder the session was started in (`CLAUDE_PROJECT_DIR`), which never follows
    /// `cd`. Home groups sessions into projects by it.
    pub project_dir: Option<String>,
    /// The working directory where the session started (the newest session start that reported
    /// one, else the first event that did). Home groups by it when there is no `project_dir`:
    /// older helpers and agents that report no project folder.
    pub start_cwd: Option<String>,
    /// Where Home puts the session: its project folder (`project_dir`, else `start_cwd`) as the
    /// backend resolved it, under the repository's main worktree when it is in a git repository
    /// (a subfolder, a linked worktree). When a Claude Desktop session's project folder is in no
    /// repository, the first folder its current run worked in (`cwd`) that is in one takes its
    /// place, for good. `null` until the folder has been looked at; the session is sent again once
    /// it has.
    pub project: Option<ProjectLocation>,
    /// The tool whose hooks report the session (Claude Code, a background job, another agent).
    pub tool: Option<ReportingTool>,
    /// The session that started this one: linked through Claude Desktop's session ids (a session
    /// started with Desktop's `start_session`), else as its producer reported it (a background
    /// job's dispatcher). Look it up by key among the other summaries; it may not be there.
    pub parent: Option<SessionKey>,
    /// The newest tool call, while it runs. Never set on an Ended session.
    pub running_tool: Option<RunningTool>,
    /// Why the session needs the user. Set exactly while the status is Needs you.
    pub attention: Option<Attention>,
    /// The error of the last turn, if it failed and nothing ran since. Never set on an Ended
    /// session.
    pub error: Option<TurnError>,
    /// Why the session ended, as the agent names it (for example `logout` or `clear`). Set only
    /// while the status is Ended, and only when the agent gave a reason.
    pub end_reason: Option<String>,
    /// The start of the last prompt.
    pub last_prompt_preview: Option<String>,
    /// The start of the agent's last message.
    pub last_message_preview: Option<String>,
    /// The earliest event's timestamp.
    pub first_event_at: Timestamp,
    /// The latest event's timestamp: when the session was last active.
    pub last_event_at: Timestamp,
    /// What the session last did: the kind of its newest event, at `last_event_at`.
    pub last_event_kind: EventKind,
}

impl From<&SessionState> for SessionSummary {
    fn from(state: &SessionState) -> Self {
        let facts = state.facts();
        Self {
            key: state.key().clone(),
            status: state.status().into(),
            status_since: state.status_since(),
            title: state.title().map(str::to_owned),
            cwd: facts.cwd.get().cloned(),
            project_dir: facts.project_dir.get().cloned(),
            start_cwd: facts.start_cwd.get().cloned(),
            project: None,
            tool: facts.tool.get().cloned(),
            parent: state.parent().cloned(),
            running_tool: state.running_tool().map(|tool| RunningTool {
                tool_name: tool.tool_name.clone(),
                summary: tool.summary.clone(),
                since: tool.since(),
            }),
            attention: state.attention().map(|attention| Attention {
                request: attention.request.clone(),
                since: attention.since(),
            }),
            error: state.error().map(|error| TurnError {
                message: error.message.clone(),
                at: error.at,
            }),
            end_reason: (state.status() == Status::Ended)
                .then(|| facts.end_reason.get().cloned())
                .flatten(),
            last_prompt_preview: facts.last_prompt_preview.get().cloned(),
            last_message_preview: facts.last_message_preview.get().cloned(),
            first_event_at: state.first_event_at(),
            last_event_at: state.last_event_at(),
            last_event_kind: state.last_event_kind(),
        }
    }
}

impl SessionSummary {
    /// The summary of `state`, with where Home puts it as far as `places` knows ([`placement`]).
    /// Never waits on the disk: a folder not resolved yet has no `project`, and its sessions are
    /// sent again once it is (see [`changes`]).
    pub fn resolved(state: &SessionState, places: &Places) -> Self {
        let mut summary = Self::from(state);
        summary.project = placement(state, places).map(|(_, location)| location);
        summary
    }
}

/// Where Home puts sessions: their folders as [`Worktrees`] resolves them, and the repository
/// each Claude Desktop session joined ([`placement`]). Shared by the commands and the change
/// events, so both show a session on the same card.
#[derive(Debug, Default)]
pub struct Places {
    worktrees: Arc<Worktrees>,
    /// Where each Desktop session was first placed on a repository's card.
    joined: Mutex<HashMap<SessionKey, Joined>>,
    /// Saves `joined` ([`Self::remembering`]), so a restart puts every session where it was,
    /// whatever the folders say by then.
    saver: Option<Saver>,
    /// The folder database `saver` writes to, pruned by [`reconcile`].
    memory: Option<Arc<FolderMemory>>,
    /// Sessions retention deleted: never placed again, so a summary built from a state read
    /// before the delete cannot save a placement [`Places::forget`] just dropped. A new
    /// committed state clears its key ([`Places::revive`]).
    ///
    /// Lock order: `joined` before `forgotten`, everywhere both are held.
    forgotten: Mutex<DeletedKeys>,
}

/// The keys of the sessions retention deleted most recently, at most [`DeletedKeys::CAP`]: what
/// keeps a state read just before a delete from bringing the session back. Only recent deletes
/// matter, since such a state is in flight for moments, so the oldest keys are dropped.
#[derive(Debug, Default)]
pub struct DeletedKeys {
    keys: HashSet<SessionKey>,
    order: VecDeque<SessionKey>,
}

impl DeletedKeys {
    /// How many keys are kept.
    pub const CAP: usize = 4096;

    /// Records a deleted session.
    pub fn insert(&mut self, key: SessionKey) {
        if self.keys.insert(key.clone()) {
            self.order.push_back(key);
        }
        while self.order.len() > Self::CAP {
            if let Some(oldest) = self.order.pop_front() {
                self.keys.remove(&oldest);
            }
        }
    }

    /// Forgets a deleted session that came back; whether it was recorded.
    pub fn remove(&mut self, key: &SessionKey) -> bool {
        let removed = self.keys.remove(key);
        if removed {
            self.order.retain(|kept| kept != key);
        }
        removed
    }

    /// Whether `key` was deleted.
    #[must_use]
    pub fn contains(&self, key: &SessionKey) -> bool {
        self.keys.contains(key)
    }

    /// How many keys are kept.
    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether none are.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Where a Desktop session was first placed on a repository's card.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Joined {
    /// The newest event the session had seen then: a `session.started` newer than it is a resume.
    seen: OrderKey,
    /// The project folder it had then: a resume that changes it places the session again.
    project_folder: String,
    /// The folder in the repository (the project folder, or one the session worked in), and the
    /// card it put the session on then, shown whatever that folder says later.
    folder: String,
    location: ProjectLocation,
}

impl Joined {
    /// Whether the session is still where it was placed: no resume since moved its project
    /// folder.
    fn holds(&self, state: &SessionState, project_folder: &str) -> bool {
        self.project_folder == project_folder
            || state.run_started().is_none_or(|run| run <= self.seen)
    }
}

/// Writes [`Places`]' placements to the folder database on a thread of its own, so placing a
/// session never waits on the disk. Dropping it waits for the writes already sent.
#[derive(Debug)]
struct Saver {
    sender: Option<std::sync::mpsc::Sender<Save>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Debug)]
enum Save {
    Put { session: String, placement: String },
    Forget { session: String },
}

impl Saver {
    fn start(memory: Arc<FolderMemory>) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<Save>();
        let thread = std::thread::Builder::new()
            .name("nakama-placements".to_owned())
            .spawn(move || {
                for save in receiver {
                    match save {
                        Save::Put { session, placement } => {
                            memory.save_placement(&session, &placement);
                        }
                        Save::Forget { session } => memory.forget_placement(&session),
                    }
                }
            })
            .map_err(|error| tracing::warn!(%error, "placements will not be saved"))
            .ok();
        Self {
            sender: thread.is_some().then_some(sender),
            thread,
        }
    }

    fn send(&self, save: Save) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(save);
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Places {
    /// Places resolved through `worktrees`, kept in memory only. For tests.
    #[cfg(test)]
    pub fn new(worktrees: Arc<Worktrees>) -> Self {
        Self {
            worktrees,
            joined: Mutex::default(),
            saver: None,
            memory: None,
            forgotten: Mutex::default(),
        }
    }

    /// Places resolved through `worktrees`, with the placements saved in `memory` (read now, on
    /// the caller's thread: one small table, at startup) and every change saved there. The
    /// placements of sessions retention deletes are forgotten ([`Self::forget`], [`reconcile`]).
    pub fn remembering(worktrees: Arc<Worktrees>, memory: Arc<FolderMemory>) -> Self {
        let joined = memory
            .placements()
            .into_iter()
            .filter_map(|(session, placement)| {
                Some((
                    serde_json::from_str::<SessionKey>(&session).ok()?,
                    serde_json::from_str::<Joined>(&placement).ok()?,
                ))
            })
            .collect();
        Self {
            worktrees,
            joined: Mutex::new(joined),
            saver: Some(Saver::start(Arc::clone(&memory))),
            memory: Some(memory),
            forgotten: Mutex::default(),
        }
    }

    /// Forgets where each of `keys` was placed, here and in the folder database, and places them
    /// no more until they come back ([`Self::revive`]): retention deleted them. Never waits on
    /// the disk.
    pub fn forget(&self, keys: &[SessionKey]) {
        // The lock order (see `forgotten`): `placement` checks `forgotten` while it holds
        // `joined`, so a session is never placed between the two steps here.
        let mut joined = self.joined();
        let mut forgotten = self.forgotten();
        for key in keys {
            forgotten.insert(key.clone());
            joined.remove(key);
            self.save(key, None);
        }
    }

    /// Places sessions retention deleted again, once a new event started them anew.
    pub fn revive<'a>(&self, keys: impl IntoIterator<Item = &'a SessionKey>) {
        let mut forgotten = self.forgotten();
        if forgotten.is_empty() {
            return;
        }
        for key in keys {
            forgotten.remove(key);
        }
    }

    fn forgotten(&self) -> std::sync::MutexGuard<'_, DeletedKeys> {
        // Each step is an insert or a remove, so the set is consistent after any panic.
        self.forgotten
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn joined(&self) -> std::sync::MutexGuard<'_, HashMap<SessionKey, Joined>> {
        // Each step is a lookup, an insert or a remove, so the map is consistent after any panic.
        self.joined
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Saves where `session` was placed, or that it no longer is (`None`).
    fn save(&self, session: &SessionKey, joined: Option<&Joined>) {
        let (Some(saver), Ok(key)) = (&self.saver, serde_json::to_string(session)) else {
            return;
        };
        saver.send(match joined.map(serde_json::to_string) {
            Some(Ok(placement)) => Save::Put {
                session: key,
                placement,
            },
            _ => Save::Forget { session: key },
        });
    }

    /// Every folder a session's place can still depend on ([`placement`]): its project folder,
    /// and for a Desktop session the folder it joined (while that placement holds), or else the
    /// folders its current run worked in. The change events send the session again when any of
    /// them resolves.
    pub fn folders(&self, state: &SessionState) -> Vec<PathBuf> {
        let facts = state.facts();
        let project = project_folder(facts);
        let mut folders: Vec<String> = project.into_iter().map(str::to_owned).collect();
        if gives_way(state) {
            let joined = self
                .joined()
                .get(state.key())
                .filter(|joined| project.is_some_and(|project| joined.holds(state, project)))
                .map(|joined| joined.folder.clone());
            match joined {
                Some(folder) => folders.push(folder),
                None => folders.extend(facts.cwds.in_run().cloned()),
            }
        }
        let mut unique: Vec<PathBuf> = Vec::new();
        for folder in folders.iter().filter(|folder| !folder.trim().is_empty()) {
            let folder = PathBuf::from(folder);
            if !unique.contains(&folder) {
                unique.push(folder);
            }
        }
        unique
    }
}

/// Whether a session may leave a project folder in no repository for one it works in: a Claude
/// Desktop session (a `host_session_id` of its own), not one nested in another's process.
fn gives_way(state: &SessionState) -> bool {
    state.host_session_id().is_some() && !state.facts().host_link.nested
}

/// Where Home puts a session, as far as `places` knows, and the folder that answer is for.
///
/// - A session that is not a Claude Desktop session (no `host_session_id`, or one inherited by a
///   session nested in another's process) is placed by its project folder ([`project_folder`]),
///   resolved: a terminal session in `~/notes` that clones something stays on the `notes` card.
/// - A Desktop session is placed by its project folder when that is in a git repository. When it
///   is in none (Desktop's per-session folder), the session joins the first folder of its current
///   run (the `cwds` since the newest `session.started`, in the order the run first worked in
///   them) that is in one. While an older folder of the run has not been looked at yet, the
///   session waits on its project folder's card, so the choice never depends on which folder
///   resolved first. A folder that cannot be read is passed over, and so is one not looked at
///   within [`nakama_core::worktree::SLOW_AFTER`] (a stuck mount). The session is sent again
///   whenever one of those folders resolves or is passed over.
/// - Once a Desktop session is on a repository's card it stays there ([`Places`]), whatever
///   arrives or resolves later, until a resume (a `session.started` newer than any event it had
///   seen) changes its project folder. The placement is saved, so a restart keeps it too.
///
/// Never waits on the disk.
fn placement(state: &SessionState, places: &Places) -> Option<(String, ProjectLocation)> {
    let facts = state.facts();
    let folder = project_folder(facts)?;
    let project = places.worktrees.get(Path::new(folder))?;
    if !gives_way(state) {
        return Some((folder.to_owned(), project.into()));
    }
    let mut joined = places.joined();
    if let Some(kept) = joined.get(state.key()) {
        if kept.holds(state, folder) {
            // The live answer while the folder is still in that repository (a branch switch);
            // else the card it joined.
            let location = places
                .worktrees
                .get(Path::new(&kept.folder))
                .map(ProjectLocation::from)
                .filter(|live| {
                    live.key == kept.location.key
                        && live.worktree.is_some() == kept.location.worktree.is_some()
                })
                .unwrap_or_else(|| kept.location.clone());
            return Some((kept.folder.clone(), location));
        }
        joined.remove(state.key());
        places.save(state.key(), None);
    }
    let found = if project.repository {
        Some((folder.to_owned(), project.clone()))
    } else {
        // While an older folder has not been looked at, or when none is in a repository: the
        // project folder's own card, for now.
        first_repository(state, folder, &places.worktrees)
    };
    let Some((by, resolution)) = found else {
        return Some((folder.to_owned(), project.into()));
    };
    let new = Joined {
        seen: state.last_event_key(),
        project_folder: folder.to_owned(),
        folder: by.clone(),
        location: resolution.into(),
    };
    // A session retention deleted: shown where it would go, never saved there. Checked while
    // `joined` is held (the lock order), so a `forget` cannot slip in before the insert.
    if places.forgotten().contains(state.key()) {
        return Some((by, new.location));
    }
    places.save(state.key(), Some(&new));
    let location = new.location.clone();
    joined.insert(state.key().clone(), new);
    Some((by, location))
}

/// The first folder of the session's current run, other than its project folder, that is in a
/// repository. `None` when none is, and also while a folder before it has not been looked at yet
/// (it is queued): the answer never depends on which folder resolved first.
fn first_repository(
    state: &SessionState,
    project_folder: &str,
    worktrees: &Worktrees,
) -> Option<(String, Resolution)> {
    for cwd in state.facts().cwds.in_run() {
        if cwd == project_folder || cwd.trim().is_empty() {
            continue;
        }
        match worktrees.look(Path::new(cwd)) {
            Look::Pending => return None,
            Look::Answer(resolution) if resolution.repository => {
                return Some((cwd.clone(), resolution));
            }
            Look::Answer(_) | Look::Unreadable => {}
        }
    }
    None
}

impl From<Resolution> for ProjectLocation {
    fn from(resolution: Resolution) -> Self {
        Self {
            key: resolution.key.to_string_lossy().into_owned(),
            path: resolution.path.to_string_lossy().into_owned(),
            worktree: resolution.worktree.map(|worktree| Worktree {
                name: worktree.name,
                branch: worktree.branch,
            }),
        }
    }
}

/// The folder Home places a session by: `project_dir`, else `start_cwd`. Blank reads as none.
fn project_folder(facts: &SessionFacts) -> Option<&str> {
    [facts.project_dir.get(), facts.start_cwd.get()]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .find(|folder| !folder.trim().is_empty())
}

/// Queues each session's project folder, and the folder that took its place ([`placement`]), for
/// the resolver, which re-reads a worktree's branch or resolves a folder seen for the first time.
/// Never waits.
fn refresh_worktrees<'a>(states: impl IntoIterator<Item = &'a SessionState>, places: &Places) {
    for state in states {
        let Some(folder) = project_folder(state.facts()) else {
            continue;
        };
        places.worktrees.refresh(Path::new(folder));
        if let Some((placed, _)) = placement(state, places)
            && placed != folder
        {
            places.worktrees.refresh(Path::new(&placed));
        }
    }
}

/// Sessions changed. Coalesced: at most one event per [`coalesce::INTERVAL`], and the last change
/// always arrives.
///
/// Holds the newest summary of every session that changed since the previous event, once per
/// session, in the order the sessions first changed. Replace each one by its `key` in the list
/// from `list_sessions`; a key not in the list is a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct SessionsChanged {
    /// The sessions that changed, each with its newest summary.
    pub sessions: Vec<SessionSummary>,
}

/// Why a session command failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionsError {
    /// The database could not be opened at startup, so there are no sessions to read. The reason
    /// was logged then.
    Unavailable,
    /// Reading the database failed.
    Storage {
        /// What went wrong.
        message: String,
    },
}

impl From<StoreError> for SessionsError {
    fn from(error: StoreError) -> Self {
        Self::Storage {
            message: error.to_string(),
        }
    }
}

/// The commands' read-only view of the database: a connection of its own, next to the ingest
/// server's writer (see the module documentation). Kept in Tauri's state.
#[derive(Debug, Clone)]
pub struct SessionReader {
    store: Option<Arc<Mutex<Store>>>,
    places: Arc<Places>,
    /// Where the states a command read are reported, once [`changes`] has started: so a session
    /// that has not changed since the app started is still sent again when its folder resolves.
    seen: Arc<OnceLock<mpsc::WeakUnboundedSender<Change>>>,
}

impl SessionReader {
    /// [`Self::open_with`], with placements kept in memory only. For tests.
    #[cfg(test)]
    pub fn open(path: &Path, worktrees: Arc<Worktrees>) -> Self {
        Self::open_with(path, Arc::new(Places::new(worktrees)))
    }

    /// Opens a connection to the database at `path`, which the ingest server has already opened
    /// and brought up to date. When that fails, the reason is logged and every read returns
    /// [`SessionsError::Unavailable`].
    ///
    /// Summaries carry where `places` puts each session.
    pub fn open_with(path: &Path, places: Arc<Places>) -> Self {
        match Store::open(path) {
            Ok(store) => Self {
                store: Some(Arc::new(Mutex::new(store))),
                places,
                seen: Arc::default(),
            },
            Err(error) => {
                tracing::error!(%error, "the session database could not be opened for reading");
                Self::unavailable()
            }
        }
    }

    /// A reader with no database, for when the ingest server could not start.
    pub fn unavailable() -> Self {
        Self {
            store: None,
            places: Arc::default(),
            seen: Arc::default(),
        }
    }

    /// Runs `read` on Tauri's blocking pool, with the connection to itself.
    async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, SessionsError> {
        let store = Arc::clone(self.store.as_ref().ok_or(SessionsError::Unavailable)?);
        async_runtime::spawn_blocking(move || {
            // A panic while reading leaves the connection as it was: reads change nothing.
            let store = store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&store)
        })
        .await
        .map_err(|error| SessionsError::Storage {
            message: format!("the read failed: {error}"),
        })?
        .map_err(SessionsError::from)
    }

    /// Every session's state, most recently active first.
    async fn states(&self) -> Result<Vec<SessionState>, SessionsError> {
        self.read(Store::sessions).await
    }

    /// Every session, most recently active first. Summaries are built after the store's lock is
    /// released, and each worktree's branch is queued for a re-read: a branch switched in an idle
    /// worktree shows in a later `sessions_changed`.
    async fn list(&self) -> Result<Vec<SessionSummary>, SessionsError> {
        let states = self.states().await?;
        // Reported before any folder is queued, so the change events index these sessions before
        // a folder's answer can arrive, and send them again when it does.
        self.report_seen(states.clone());
        refresh_worktrees(&states, &self.places);
        Ok(states
            .iter()
            .map(|state| SessionSummary::resolved(state, &self.places))
            .collect())
    }

    /// One session, or `None` when there is no session with that key.
    async fn get(&self, key: SessionKey) -> Result<Option<SessionSummary>, SessionsError> {
        let state = self.read(move |store| store.session(&key)).await?;
        // Before queueing the folder: see `list`.
        self.report_seen(state.iter().cloned().collect());
        refresh_worktrees(&state, &self.places);
        Ok(state
            .as_ref()
            .map(|state| SessionSummary::resolved(state, &self.places)))
    }

    /// Hands states a command read to the change events, if they have started.
    fn report_seen(&self, states: Vec<SessionState>) {
        if let Some(seen) = self.seen.get().and_then(mpsc::WeakUnboundedSender::upgrade) {
            let _ = seen.send(Change::Seen(states));
        }
    }
}

/// Lists every session, most recently active first. Rejects with a `SessionsError` when the
/// database is unavailable or cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn list_sessions(
    reader: State<'_, SessionReader>,
) -> Result<Vec<SessionSummary>, SessionsError> {
    reader.list().await
}

/// Gets one session by its key; `null` when there is none. Rejects with a `SessionsError` when
/// the database is unavailable or cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn get_session(
    reader: State<'_, SessionReader>,
    key: SessionKey,
) -> Result<Option<SessionSummary>, SessionsError> {
    reader.get(key).await
}

/// Sessions retention deleted from the store (ING-6). Drop each one by its `key`; it comes back
/// only through a later `sessions_changed`, as a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct SessionsRemoved {
    /// The deleted sessions' keys.
    pub sessions: Vec<SessionKey>,
}

/// Starts the task that turns committed changes into coalesced [`SessionsChanged`] events, passed
/// to `emit`, and returns the callbacks for the ingest server to call after each commit and after
/// retention deletes sessions, whose keys go to `emit_removed` as [`SessionsRemoved`].
///
/// The callbacks only queue the changes, so the store thread never waits on the UI. The task ends
/// once both callbacks are dropped (the server stopped), after emitting what was still queued.
///
/// Project folders are resolved on the reader's [`Worktrees`] threads, never on the store thread:
/// the callback only queues each changed session's folder. When a folder's answer arrives or its
/// worktree's branch changes, the sessions that depend on it ([`Places::folders`]) are sent again with the
/// next event, from the newest states the task keeps (see [`coalesce`]); the store is not read.
///
/// Also queues one [`reconcile`] now, for sessions deleted by a run that stopped before it
/// forgot them.
pub fn changes(
    reader: &SessionReader,
    emit: impl FnMut(SessionsChanged) + Send + 'static,
    emit_removed: impl FnMut(SessionsRemoved) + Send + 'static,
) -> (
    impl FnMut(Vec<SessionState>) + Send + 'static,
    impl FnMut(Vec<SessionKey>) + Send + 'static,
) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let places = Arc::clone(&reader.places);
    let cache = Arc::clone(&places);
    let summarize = move |state: &SessionState| SessionSummary::resolved(state, &cache);
    let indexed = Arc::clone(&places);
    async_runtime::spawn(coalesce::run(
        receiver,
        coalesce::INTERVAL,
        summarize,
        move |state: &SessionState| indexed.folders(state),
        emit,
        emit_removed,
    ));

    // Weak, so the task still ends once the callbacks below are dropped.
    let _ = reader.seen.set(sender.downgrade());
    let resolved = sender.downgrade();
    places.worktrees.on_change(move |folder| {
        if let Some(resolved) = resolved.upgrade() {
            let _ = resolved.send(Change::Resolved(folder.to_path_buf()));
        }
    });
    async_runtime::spawn(reconcile(reader.clone()));

    let removed = sender.clone();
    let removing = reader.clone();
    let on_change = move |changed: Vec<SessionState>| {
        // A deleted session that an event started anew is placed again.
        places.revive(changed.iter().map(SessionState::key));
        refresh_worktrees(&changed, &places);
        // Fails only once the task is gone, when nobody is listening any more.
        let _ = sender.send(Change::Committed(changed));
    };
    let on_removed = move |keys: Vec<SessionKey>| {
        removing.places.forget(&keys);
        let _ = removed.send(Change::Removed(keys));
        async_runtime::spawn(reconcile(removing.clone()));
    };
    (on_change, on_removed)
}

/// Brings the folder database in line with the stored sessions after retention deleted some:
/// forgets the placements of sessions no longer stored, and the saved answers of folders no stored
/// session names (its project folder, starting folder, the folders it worked in, the folder it
/// joined). Reads the store on the blocking pool; never runs on the store thread.
///
/// The placements are taken before the store is read, so a session placed meanwhile is never
/// taken for a deleted one. A folder answer saved meanwhile for a new session may be dropped; the
/// answers are a cache, and the folder is looked at again when it changes.
async fn reconcile(reader: SessionReader) {
    let Some(memory) = reader.places.memory.clone() else {
        return;
    };
    let placed: Vec<SessionKey> = reader.places.joined().keys().cloned().collect();
    let stored = match reader.states().await {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(?error, "could not read the sessions to prune saved folders");
            return;
        }
    };
    let keys: HashSet<&SessionKey> = stored.iter().map(SessionState::key).collect();
    let gone: Vec<SessionKey> = placed
        .into_iter()
        .filter(|key| !keys.contains(key))
        .collect();
    reader.places.forget(&gone);

    let mut keep: HashSet<String> = HashSet::new();
    for state in &stored {
        let facts = state.facts();
        keep.extend(facts.project_dir.get().cloned());
        keep.extend(facts.start_cwd.get().cloned());
        keep.extend(facts.cwds.iter().cloned());
    }
    for joined in reader.places.joined().values() {
        keep.insert(joined.folder.clone());
        keep.insert(joined.project_folder.clone());
    }
    let pruned = async_runtime::spawn_blocking(move || memory.retain_folders(&keep)).await;
    if let Ok(pruned) = pruned
        && pruned > 0
    {
        tracing::info!(
            pruned,
            "forgot the saved answers of folders no session names"
        );
    }
}
