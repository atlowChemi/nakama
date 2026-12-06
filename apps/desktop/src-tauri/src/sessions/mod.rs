//! Sessions for the webview (ING-4, PRD 03 FR-19): the summary type the UI consumes, the typed
//! `list_sessions` and `get_session` commands, the `sessions_changed` event, and
//! `mark_session_read` (ING-8, FR-18b).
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
//! # Ignored sessions
//!
//! Sessions the ignore list matches (PRD 03 FR-18, [`nakama_core::ignore`]) never leave the
//! bridge: `list_sessions` and `get_session` leave them out, and a change event names them under
//! `hidden` instead of sending their summary, so the UI drops one it already shows (a session
//! whose repository resolved onto an ignored folder after it was first sent). The list is read
//! for every summary. When it changes ([`SessionReader::refilter`]), every session is sent again
//! with the next event: visible ones as summaries, ignored ones under `hidden`. The menu bar and
//! notifications must take their sessions from here, so they never see an ignored one either.
//!
//! # Pinned projects
//!
//! The commands write one thing: the projects pinned on Home (PRD 07 FR-5b, `crate::pins`), a
//! small table of the same database. A third connection of the reader's own writes them, waiting
//! for the ingest server's write lock like any other writer (up to the store's busy timeout); a
//! pin is one short transaction. It is apart from the reading connection, so reads never queue
//! behind a pin that waits for the lock.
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
use std::time::Duration;

use nakama_core::ignore::{Ignore, Matcher};
use nakama_core::ingest::{MarkSeenError, SeenWriter};
use nakama_core::launcher::{Launcher, LauncherKind};
use nakama_core::liveness::Unwatched;
use nakama_core::reducer::{OrderKey, SessionFacts, SessionState, Status};
use nakama_core::store::{FolderMemory, PinnedProject, Store, StoreError};
use nakama_core::worktree::{Look, Resolution, Worktrees};
use nakama_schema::{AttentionRequest, EventKind, Plan, ReportingTool, SessionKey, Timestamp};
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

/// The agent process of a session, as the details rail shows it (PRD 08 FR-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct SessionProcess {
    /// The agent process's PID, from its newest event.
    pub pid: u32,
    /// Whether it still runs, as far as Nakama knows.
    pub liveness: ProcessLiveness,
}

/// Whether a session's process still runs, as far as Nakama knows (PRD 03 FR-14 and FR-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProcessLiveness {
    /// The session is open and liveness follows its process ([`nakama_core::liveness::watchable`]):
    /// its exit would end the session, so it runs.
    Running,
    /// The session ended because its process exited.
    Exited,
    /// Nakama does not follow this process: another agent's PID (which may be a short-lived
    /// shell), one liveness could not watch ([`Places::following`]), or a session that ended for
    /// another reason (its process may host the next one).
    Unknown,
}

impl SessionProcess {
    /// The process of `state`, when its events named one.
    fn of(state: &SessionState) -> Option<Self> {
        let pid = *state.facts().pid.get()?;
        let liveness = if nakama_core::liveness::watchable(state) {
            ProcessLiveness::Running
        } else if state.status() == Status::Ended
            && state.facts().end_reason.get().map(String::as_str)
                == Some(nakama_core::liveness::PROCESS_EXITED_REASON)
        {
            ProcessLiveness::Exited
        } else {
            ProcessLiveness::Unknown
        };
        Some(Self { pid, liveness })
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

/// A sub-agent a session is running (HKH-6): started and not stopped, in the foreground or in
/// the background after the turn that started it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Subagent {
    /// The agent's id for the sub-agent, as a sub-agent's wait names it (`Attention.agent_id`).
    pub agent_id: String,
    /// The sub-agent's type, as the agent names it (Claude Code's `general-purpose`, `Explore`).
    pub agent_type: Option<String>,
}

/// Why a session needs the user, and since when (PRD 03 FR-13): one wait. Its kind is the
/// request's `type`: a permission (tool and one-line summary) or a question (the ask, its options
/// and where it came from).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct Attention {
    /// The permission (tool and summary) or question (with options) the session waits on.
    pub request: AttentionRequest,
    /// When the session started waiting, in microseconds since 1970.
    pub since: Timestamp,
    /// The sub-agent that waits, by the agent's id for it; `null` for the session's main agent.
    /// A sub-agent can wait after the main agent's turn ended.
    pub agent_id: Option<String>,
    /// The MCP server whose form waits, for a question from one (`mcp_elicitation`).
    pub mcp_server: Option<String>,
    /// The tool call the wait belongs to, when known, as the transcript names it: the
    /// conversation matches the wait to that call. Left out when not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
}

impl From<&nakama_core::reducer::Attention> for Attention {
    fn from(attention: &nakama_core::reducer::Attention) -> Self {
        Self {
            request: attention.request.clone(),
            since: attention.since(),
            agent_id: attention.agent_id.clone(),
            mcp_server: attention.mcp_server.clone(),
            tool_use_id: attention.tool_use_id.clone(),
        }
    }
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

/// What kind of app launched a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LaunchingAppKind {
    /// Claude Desktop.
    ClaudeDesktop,
    /// A terminal app, or a terminal multiplexer or remote shell (`tmux`, `ssh`).
    Terminal,
    /// An IDE or editor.
    Ide,
    /// Any other app, such as another agent app.
    Other,
}

/// The app that launched a session (PRD 03 FR-17), found by walking the agent process's ancestry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LaunchingApp {
    /// What kind of app it is.
    pub kind: LaunchingAppKind,
    /// Its name as shown, such as `Claude Desktop`, `Terminal` or `VS Code`; for another app, its
    /// bundle's name.
    pub name: String,
}

impl From<&Launcher> for LaunchingApp {
    fn from(launcher: &Launcher) -> Self {
        Self {
            kind: match launcher.kind {
                LauncherKind::ClaudeDesktop => LaunchingAppKind::ClaudeDesktop,
                LauncherKind::Terminal => LaunchingAppKind::Terminal,
                LauncherKind::Ide => LaunchingAppKind::Ide,
                LauncherKind::Other => LaunchingAppKind::Other,
            },
            name: launcher.name.clone(),
        }
    }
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
    /// (a subfolder, a linked worktree). When a session's project folder is in no repository, the
    /// first folder its current run worked in that is in one (a `cwd`, or a folder its tool calls
    /// name) takes its place, for good. `null` until the folder has been looked at; the session is
    /// sent again once it has.
    pub project: Option<ProjectLocation>,
    /// The tool whose hooks report the session (Claude Code, a background job, another agent).
    pub tool: Option<ReportingTool>,
    /// The app that launched the session (Claude Desktop, a terminal, an IDE, another app).
    /// `null` when it is not known: the process was gone when the session was first seen, or
    /// nothing in its ancestry is known.
    pub launcher: Option<LaunchingApp>,
    /// The session that started this one: linked through Claude Desktop's session ids (a session
    /// started with Desktop's `start_session`), else as its producer reported it (a background
    /// job's dispatcher). Look it up by key among the other summaries; it may not be there.
    pub parent: Option<SessionKey>,
    /// The newest tool call, while it runs. Never set on an Ended session.
    pub running_tool: Option<RunningTool>,
    /// Why the session needs the user: the wait it has waited on longest. Set exactly while the
    /// status is Needs you.
    pub attention: Option<Attention>,
    /// Every wait the session needs the user for, oldest first: at most one for the main agent
    /// and one for each sub-agent. Empty unless the status is Needs you; `attention` is the first.
    pub attentions: Vec<Attention>,
    /// The error of the last turn, if it failed and nothing ran since. Never set on an Ended
    /// session.
    pub error: Option<TurnError>,
    /// The agent's current plan with its progress (Claude Desktop's `update_plan`, Claude Code's
    /// `TodoWrite`), if it shared one.
    pub plan: Option<Plan>,
    /// When the hooks last reported a change to `plan`; `null` without one. The conversation's
    /// own plan replaces it when that is newer.
    pub plan_at: Option<Timestamp>,
    /// The agent's permission mode, as it names it (`default`, `plan`, `auto`,
    /// `bypassPermissions`); `null` when it has not reported one.
    pub permission_mode: Option<String>,
    /// The agent's reasoning effort, as it names it (`high`); `null` when it has not reported one.
    pub effort: Option<String>,
    /// The agent process and whether it still runs; `null` when no event named a PID.
    pub process: Option<SessionProcess>,
    /// The transcript file the agent reported, as it wrote the path; `null` when it reported none.
    /// Nakama never reads it here; `reveal_transcript` shows it in Finder.
    pub transcript_path: Option<String>,
    /// The sub-agents the session is running, by id. A background sub-agent stays here after
    /// the turn that started it ended, until it stops. Empty on an Ended session.
    pub subagents: Vec<Subagent>,
    /// Why the session ended, as the agent names it (for example `logout` or `clear`). Set only
    /// while the status is Ended, and only when the agent gave a reason.
    pub end_reason: Option<String>,
    /// The start of the last prompt.
    pub last_prompt_preview: Option<String>,
    /// The start of the agent's last message.
    pub last_message_preview: Option<String>,
    /// When the agent last posted a message: its newest turn that finished with one.
    pub last_message_at: Option<Timestamp>,
    /// Unread (PRD 03 FR-18b): the session is Idle and its agent posted a message since your
    /// last prompt that you have not seen. A presentation state layered on Idle, never set with
    /// another status, and never part of the menu bar badge. It clears when you open the session's
    /// conversation or mark it read through `last_message_at` (`mark_session_read`), or send it a
    /// new prompt.
    pub unread: bool,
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
            launcher: state.launcher().map(LaunchingApp::from),
            parent: state.parent().cloned(),
            running_tool: state.running_tool().map(|tool| RunningTool {
                tool_name: tool.tool_name.clone(),
                summary: tool.summary.clone(),
                since: tool.since(),
            }),
            attention: state.attention().as_ref().map(Attention::from),
            attentions: state.attentions().iter().map(Attention::from).collect(),
            plan: facts.current_plan(),
            plan_at: facts.plan_updated_at(),
            permission_mode: facts.permission_mode.get().cloned(),
            effort: facts.effort.get().cloned(),
            process: SessionProcess::of(state),
            transcript_path: facts.transcript_path.get().cloned(),
            subagents: state
                .running_subagents()
                .into_iter()
                .map(|agent| Subagent {
                    agent_id: agent.agent_id,
                    agent_type: agent.agent_type,
                })
                .collect(),
            error: state.error().map(|error| TurnError {
                message: error.message.clone(),
                at: error.at,
            }),
            end_reason: (state.status() == Status::Ended)
                .then(|| facts.end_reason.get().cloned())
                .flatten(),
            last_prompt_preview: facts.last_prompt_preview.get().cloned(),
            last_message_preview: facts.last_message_preview.get().cloned(),
            last_message_at: state.last_message_at(),
            unread: state.unread(),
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
        if let Some(process) = &mut summary.process
            && process.liveness == ProcessLiveness::Running
            && !places.follows(state)
        {
            process.liveness = ProcessLiveness::Unknown;
        }
        summary
    }

    /// [`Self::resolved`], unless the ignore list hides the session ([`hidden`]).
    pub fn visible(state: &SessionState, places: &Places, ignore: &Matcher) -> Option<Self> {
        let summary = Self::resolved(state, places);
        (!hidden(state, &summary, ignore)).then_some(summary)
    }
}

/// Whether the ignore list hides a session: by its project folder, the folder it started in, the
/// repository Home groups it under (as far as it has resolved), or its launcher.
fn hidden(state: &SessionState, summary: &SessionSummary, ignore: &Matcher) -> bool {
    if ignore.is_empty() {
        return false;
    }
    let facts = state.facts();
    let project = summary.project.as_ref();
    let folders = [
        facts.project_dir.get().map(String::as_str),
        facts.start_cwd.get().map(String::as_str),
        project.map(|project| project.key.as_str()),
        project.map(|project| project.path.as_str()),
    ];
    ignore.hides(folders.into_iter().flatten(), state.launcher())
}

/// Where Home puts sessions: their folders as [`Worktrees`] resolves them, and the repository
/// each session joined ([`placement`]). Shared by the commands and the change events, so both
/// show a session on the same card.
#[derive(Debug, Default)]
pub struct Places {
    worktrees: Arc<Worktrees>,
    /// Where each session was first placed on a repository's card.
    joined: Mutex<HashMap<SessionKey, Joined>>,
    /// Saves the placements in `joined` that took another folder's place
    /// ([`Self::remembering`]), so a restart puts every such session where it was, whatever the
    /// folders say by then.
    saver: Option<Saver>,
    /// The folder database `saver` writes to, pruned by [`reconcile`].
    memory: Option<Arc<FolderMemory>>,
    /// Sessions retention deleted: never placed again, so a summary built from a state read
    /// before the delete cannot save a placement [`Places::forget`] just dropped. A new
    /// committed state clears its key ([`Places::revive`]).
    ///
    /// Lock order: `joined` before `forgotten`, everywhere both are held.
    forgotten: Mutex<DeletedKeys>,
    /// Folders a session is never placed by, though it worked in them ([`Self::passing_over`]).
    passed_over: PassedOver,
    /// Which sessions' processes liveness follows ([`Self::following`]).
    liveness: Option<Arc<Unwatched>>,
}

/// Folders [`first_repository`] passes over (spec question Q83): Claude's own folders, which a
/// session reads (skills, memory, plugins) before it works in its repository, and folders the
/// ignore list matches.
#[derive(Debug, Default)]
struct PassedOver {
    /// Claude's own folders ([`claude_folders`]).
    claude: Vec<PathBuf>,
    ignore: Option<Arc<Ignore>>,
}

impl PassedOver {
    /// Whether `folders` (a candidate, or the repository it resolved into) include one passed
    /// over. Reads nothing from the disk.
    fn any<'a>(
        &self,
        matcher: Option<&Matcher>,
        folders: impl IntoIterator<Item = &'a Path>,
    ) -> bool {
        folders.into_iter().any(|folder| {
            self.claude.iter().any(|own| folder.starts_with(own))
                || matcher.is_some_and(|matcher| {
                    folder
                        .to_str()
                        .is_some_and(|folder| matcher.hides_folder(folder))
                })
        })
    }
}

/// Claude's own folders under `home`: Claude Code's config folder (`~/.claude`, and
/// `config_dir`, `CLAUDE_CONFIG_DIR`, when it is set), which holds plugin marketplaces cloned with
/// git and is kept in git by some, and Claude Desktop's support folder
/// (`~/Library/Application Support/Claude`), which holds its sessions' own folders.
#[must_use]
pub fn claude_folders(home: Option<&Path>, config_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = home
        .map(|home| {
            vec![
                home.join(".claude"),
                home.join("Library/Application Support/Claude"),
            ]
        })
        .unwrap_or_default();
    folders.extend(
        config_dir
            .filter(|dir| dir.is_absolute())
            .map(Path::to_path_buf),
    );
    folders
}

/// [`claude_folders`] for this user: the home folder, and `CLAUDE_CONFIG_DIR` when it is set.
#[must_use]
pub fn claude_folders_from_env() -> Vec<PathBuf> {
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    claude_folders(std::env::home_dir().as_deref(), config_dir.as_deref())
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

/// The format placements are saved in ([`SavedPlacement`]): the JSON of [`Joined`], with the
/// [`OrderKey`], [`ProjectLocation`] and [`Worktree`] in it.
///
/// Bump it whenever that JSON changes shape (`placement_rows_keep_their_shape` fails until it
/// is), and teach [`loaded`] to read the old format, or to drop it on purpose: a dropped row's
/// session is placed again by today's rule, which may put it on another card than before.
const PLACEMENT_FORMAT: u32 = 1;

/// A placement as it is saved: [`Joined`]'s fields, and the format they were written in.
#[derive(Debug, Serialize)]
struct SavedPlacement<'a> {
    format: u32,
    #[serde(flatten)]
    joined: &'a Joined,
}

/// The format of a saved placement, read before the rest so a row of another format is never
/// parsed as today's. Rows saved before formats existed have none: they are format 1, the shape
/// they were written in.
#[derive(Debug, Deserialize)]
struct SavedFormat {
    #[serde(default = "first_format")]
    format: u32,
}

const fn first_format() -> u32 {
    1
}

/// What a saved placement row reads as.
#[derive(Debug)]
enum Loaded {
    /// A placement to keep.
    Placement(SessionKey, Joined),
    /// Written by a newer Nakama: left on disk as it is, and not used. The session is placed
    /// again, and saving that placement replaces the row.
    Newer,
    /// Cannot be read (an unknown older format, or a row that does not parse): deleted, and the
    /// session placed again.
    Unusable,
}

/// Reads one saved placement row ([`PLACEMENT_FORMAT`]).
fn loaded(session: &str, placement: &str) -> Loaded {
    let Ok(SavedFormat { format }) = serde_json::from_str::<SavedFormat>(placement) else {
        return Loaded::Unusable;
    };
    match format {
        PLACEMENT_FORMAT => match (
            serde_json::from_str::<SessionKey>(session),
            serde_json::from_str::<Joined>(placement),
        ) {
            (Ok(key), Ok(joined)) => Loaded::Placement(key, joined),
            _ => Loaded::Unusable,
        },
        newer if newer > PLACEMENT_FORMAT => Loaded::Newer,
        _ => Loaded::Unusable,
    }
}

/// Where a session was first placed on a repository's card.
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

    /// Whether another folder took the project folder's place: only such placements are saved.
    /// A project folder in a repository places its session by itself after a restart too (and
    /// its answer is saved with the folder's, should the folder be deleted).
    fn took_its_place(&self) -> bool {
        self.folder != self.project_folder
    }
}

/// Where placements are saved: the folder database ([`FolderMemory`]), or a stand-in in tests.
pub trait PlacementRows: Send + Sync {
    /// Every saved placement, as (session, placement) JSON pairs.
    fn placements(&self) -> Vec<(String, String)>;
    /// Saves `session`'s placement, replacing any saved before.
    fn save_placement(&self, session: &str, placement: &str);
    /// Drops `session`'s saved placement.
    fn forget_placement(&self, session: &str);
}

impl PlacementRows for FolderMemory {
    fn placements(&self) -> Vec<(String, String)> {
        Self::placements(self)
    }

    fn save_placement(&self, session: &str, placement: &str) {
        Self::save_placement(self, session, placement);
    }

    fn forget_placement(&self, session: &str) {
        Self::forget_placement(self, session);
    }
}

/// How long the app waits at exit for the change events to end and the placements still queued
/// to be saved ([`SessionReader::finish`]): each statement waits at most 100 ms for a lock, so
/// this only runs out when the disk itself does not answer.
pub const SAVE_WAIT_AT_EXIT: Duration = Duration::from_secs(2);

/// Writes [`Places`]' placements to the folder database on a thread of its own, so placing a
/// session never waits on the disk. [`Self::flush`] waits, for a bounded time, for the writes
/// sent so far; dropping it waits for them without a bound.
#[derive(Debug)]
struct Saver {
    sender: Option<std::sync::mpsc::Sender<Save>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Debug)]
enum Save {
    Put {
        session: String,
        placement: String,
    },
    Forget {
        session: String,
    },
    /// Answered once every write sent before it is done.
    Flush(std::sync::mpsc::SyncSender<()>),
}

impl Saver {
    fn start(rows: Arc<dyn PlacementRows>) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel::<Save>();
        let thread = std::thread::Builder::new()
            .name("nakama-placements".to_owned())
            .spawn(move || {
                for save in receiver {
                    match save {
                        Save::Put { session, placement } => {
                            rows.save_placement(&session, &placement);
                        }
                        Save::Forget { session } => rows.forget_placement(&session),
                        // The flusher may have stopped waiting.
                        Save::Flush(done) => drop(done.try_send(())),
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

    /// Waits up to `wait` for every write sent so far to be done. Whether they all were.
    fn flush(&self, wait: Duration) -> bool {
        let Some(sender) = &self.sender else {
            return true;
        };
        let (done, finished) = std::sync::mpsc::sync_channel(1);
        sender.send(Save::Flush(done)).is_ok() && finished.recv_timeout(wait).is_ok()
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
            passed_over: PassedOver::default(),
            liveness: None,
        }
    }

    /// Places that never place a session by a folder in `claude` ([`claude_folders`]), or by
    /// one `ignore` lists, as it is when the session is placed.
    #[must_use]
    pub fn passing_over(mut self, claude: Vec<PathBuf>, ignore: Option<Arc<Ignore>>) -> Self {
        self.passed_over = PassedOver { claude, ignore };
        self
    }

    /// Summaries say a session's process runs only while `liveness` follows it, not when
    /// liveness could not watch it or does not run ([`ProcessLiveness`]). Without it, every
    /// [`nakama_core::liveness::watchable`] session's process counts as followed.
    #[must_use]
    pub fn following(mut self, liveness: Arc<Unwatched>) -> Self {
        self.liveness = Some(liveness);
        self
    }

    /// Whether liveness follows `state`'s process.
    fn follows(&self, state: &SessionState) -> bool {
        self.liveness.as_ref().map_or_else(
            || nakama_core::liveness::watchable(state),
            |liveness| liveness.watches(state),
        )
    }

    /// Places resolved through `worktrees`, with the placements saved in the folder database
    /// `memory` ([`Self::with_rows`]). The placements of sessions retention deletes are forgotten
    /// ([`Self::forget`], [`reconcile`]).
    pub fn remembering(worktrees: Arc<Worktrees>, memory: Arc<FolderMemory>) -> Self {
        Self::with_rows(worktrees, Arc::clone(&memory) as _, Some(memory))
    }

    /// Places resolved through `worktrees`, with the placements saved in `rows` (read now, on
    /// the caller's thread: one small table, at startup) and every change saved there; `memory`
    /// is the folder database, when `rows` is one. A row of another format is handled as
    /// [`PLACEMENT_FORMAT`] says. A row placing a session by its own project folder (saved by
    /// earlier builds) is deleted: that folder places it by itself.
    pub fn with_rows(
        worktrees: Arc<Worktrees>,
        rows: Arc<dyn PlacementRows>,
        memory: Option<Arc<FolderMemory>>,
    ) -> Self {
        let mut joined = HashMap::new();
        let mut unusable = Vec::new();
        let mut newer = 0_usize;
        for (session, placement) in rows.placements() {
            match loaded(&session, &placement) {
                Loaded::Placement(key, placement) if placement.took_its_place() => {
                    joined.insert(key, placement);
                }
                Loaded::Newer => newer += 1,
                // A placement by the session's own folder is of no use (no longer created), so it
                // is dropped too.
                Loaded::Placement(..) | Loaded::Unusable => unusable.push(session),
            }
        }
        if newer > 0 {
            tracing::warn!(
                newer,
                "placements saved by a newer Nakama are not used; those sessions are placed again"
            );
        }
        if !unusable.is_empty() {
            tracing::info!(
                dropped = unusable.len(),
                "saved placements that cannot be read, or that place a session by its own folder, \
                 are dropped; those sessions are placed again"
            );
        }
        let saver = Saver::start(rows);
        for session in unusable {
            saver.send(Save::Forget { session });
        }
        Self {
            worktrees,
            joined: Mutex::new(joined),
            saver: Some(saver),
            memory,
            forgotten: Mutex::default(),
            passed_over: PassedOver::default(),
            liveness: None,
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

    /// Waits up to `wait` for the placements queued so far to be saved, as the app exits.
    /// Whether they all were.
    pub fn flush(&self, wait: Duration) -> bool {
        self.saver.as_ref().is_none_or(|saver| saver.flush(wait))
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
        let row = joined.map(|joined| {
            serde_json::to_string(&SavedPlacement {
                format: PLACEMENT_FORMAT,
                joined,
            })
        });
        saver.send(match row {
            Some(Ok(placement)) => Save::Put {
                session: key,
                placement,
            },
            _ => Save::Forget { session: key },
        });
    }

    /// Every folder a session's place can still depend on ([`placement`]): its project folder,
    /// and the folder it joined (while that placement holds), or else the folders its current run
    /// worked in. The change events send the session again when any of them resolves.
    pub fn folders(&self, state: &SessionState) -> Vec<PathBuf> {
        let facts = state.facts();
        let project = project_folder(facts);
        let mut folders: Vec<String> = project.into_iter().map(str::to_owned).collect();
        let joined = self
            .joined()
            .get(state.key())
            .filter(|joined| project.is_some_and(|project| joined.holds(state, project)))
            .map(|joined| joined.folder.clone());
        match joined {
            Some(folder) => folders.push(folder),
            None => folders.extend(facts.cwds.in_run().cloned()),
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

/// Where Home puts a session, as far as `places` knows, and the folder that answer is for (spec
/// question Q83). The same for every session, whatever started it: Claude Desktop, a terminal,
/// or another session's shell.
///
/// - A session is placed by its project folder ([`project_folder`]) when that is in a git
///   repository.
/// - When it is in none (Desktop's per-session folder, `~/notes`, the home folder), the session
///   joins the first folder of its current run that is in one: the folders since the newest
///   `session.started` (each event's `cwd`, and the folders its tool calls name, `tool.started`'s
///   `folders`), in the order the run first worked in them. While an older folder of the run has
///   not been looked at yet, the session waits on its project folder's card, so the choice never
///   depends on which folder resolved first. A folder that cannot be read is passed over, and so
///   is one not looked at within [`nakama_core::worktree::SLOW_AFTER`] of a resolver starting on
///   it (a stuck mount). A folder still queued behind stuck mounts has not been looked at, so it
///   is waited for, never passed over. The session is sent again whenever one of those folders
///   resolves or is passed over. Claude's own folders and ignored ones never place a session
///   ([`Places::passing_over`]). A session that never works in a repository stays on its project
///   folder's card.
/// - Once a session is on a repository's card it stays there ([`Places`]), whatever arrives or
///   resolves later, until a resume (a `session.started` newer than any event it had seen)
///   changes its project folder. When the card came from another folder than the project folder,
///   the placement is saved, so a restart keeps it too.
///
/// Never waits on the disk.
fn placement(state: &SessionState, places: &Places) -> Option<(String, ProjectLocation)> {
    let facts = state.facts();
    let folder = project_folder(facts)?;
    let project = places.worktrees.get(Path::new(folder))?;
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
        first_repository(state, folder, places)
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
    // Kept in memory either way, so the card holds for as long as the app runs.
    if new.took_its_place() {
        places.save(state.key(), Some(&new));
    }
    let location = new.location.clone();
    joined.insert(state.key().clone(), new);
    Some((by, location))
}

/// The first folder of the session's current run, other than its project folder, that is in a
/// repository. `None` when none is, and also while a folder before it has not been looked at yet
/// (it is queued): the answer never depends on which folder resolved first. Folders [`Places`]
/// passes over (Claude's own, and ignored ones) are skipped, whether by the folder or by the
/// repository it is in, and never wait for the disk.
fn first_repository(
    state: &SessionState,
    project_folder: &str,
    places: &Places,
) -> Option<(String, Resolution)> {
    let matcher = places
        .passed_over
        .ignore
        .as_ref()
        .map(|ignore| ignore.matcher())
        .filter(|matcher| !matcher.is_empty());
    let passed_over = |folders: &[&Path]| {
        places
            .passed_over
            .any(matcher.as_deref(), folders.iter().copied())
    };
    for cwd in state.facts().cwds.in_run() {
        if cwd == project_folder || cwd.trim().is_empty() || passed_over(&[Path::new(cwd)]) {
            continue;
        }
        match places.worktrees.look(Path::new(cwd)) {
            Look::Pending => return None,
            Look::Answer(resolution)
                if resolution.repository && !passed_over(&[&resolution.key, &resolution.path]) =>
            {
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
    /// Sessions the ignore list now hides: drop each one shown with this key. Never in
    /// `sessions`. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<SessionKey>,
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
    /// The connection that writes the pinned projects (module docs), apart from `store`.
    pins: Option<Arc<Mutex<Store>>>,
    places: Arc<Places>,
    /// The ignore list in effect, read for every summary.
    ignore: Arc<Ignore>,
    /// Where the states a command read are reported, once [`changes`] has started: so a session
    /// that has not changed since the app started is still sent again when its folder resolves.
    seen: Arc<OnceLock<mpsc::WeakUnboundedSender<Change>>>,
    /// Told when [`changes`]' task has ended, after its last event: see [`Self::finish`].
    drained: Arc<OnceLock<Mutex<std::sync::mpsc::Receiver<()>>>>,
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
                pins: Store::open(path)
                    .inspect_err(|error| {
                        tracing::error!(%error, "the session database could not be opened for pins");
                    })
                    .ok()
                    .map(|pins| Arc::new(Mutex::new(pins))),
                places,
                ignore: Arc::default(),
                seen: Arc::default(),
                drained: Arc::default(),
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
            pins: None,
            places: Arc::default(),
            ignore: Arc::default(),
            seen: Arc::default(),
            drained: Arc::default(),
        }
    }

    /// Hides the sessions `ignore` lists, as it changes. Without it, nothing is hidden.
    #[must_use]
    pub fn with_ignore(mut self, ignore: Arc<Ignore>) -> Self {
        self.ignore = ignore;
        self
    }

    /// The ignore list in effect.
    pub fn ignore(&self) -> &Arc<Ignore> {
        &self.ignore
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

    /// Runs `write` on Tauri's blocking pool, with the pins' connection to itself (module docs).
    /// It may wait for the ingest server's write lock, up to the store's busy timeout; only other
    /// pin writes wait for it meanwhile, never reads.
    async fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&mut Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, SessionsError> {
        let store = Arc::clone(self.pins.as_ref().ok_or(SessionsError::Unavailable)?);
        async_runtime::spawn_blocking(move || {
            // A write runs in one transaction: a panic in it leaves the database as it was.
            let mut store = store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            write(&mut store)
        })
        .await
        .map_err(|error| SessionsError::Storage {
            message: format!("the write failed: {error}"),
        })?
        .map_err(SessionsError::from)
    }

    /// The projects pinned on Home, the first pinned first.
    pub async fn pinned_projects(&self) -> Result<Vec<PinnedProject>, SessionsError> {
        self.read(Store::pinned_projects).await
    }

    /// Pins `project` after the others; returns every pinned project.
    pub async fn pin_project(&self, project: String) -> Result<Vec<PinnedProject>, SessionsError> {
        self.write(move |store| store.pin_project(&project)).await
    }

    /// Unpins `project`; returns every pinned project.
    pub async fn unpin_project(
        &self,
        project: String,
    ) -> Result<Vec<PinnedProject>, SessionsError> {
        self.write(move |store| store.unpin_project(&project)).await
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
        let ignore = self.ignore.matcher();
        Ok(states
            .iter()
            .filter_map(|state| SessionSummary::visible(state, &self.places, &ignore))
            .collect())
    }

    /// Every visible session, most recently active first, as far as the folders have resolved, for
    /// readers inside the app (the menu bar count). Unlike [`Self::list`], it does not hand the
    /// sessions to the change events or queue their worktrees for a re-read; like any summary, it
    /// asks once about a folder never looked at.
    pub async fn visible_summaries(&self) -> Result<Vec<SessionSummary>, SessionsError> {
        let states = self.states().await?;
        let ignore = self.ignore.matcher();
        Ok(states
            .iter()
            .filter_map(|state| SessionSummary::visible(state, &self.places, &ignore))
            .collect())
    }

    /// One session, or `None` when there is no session with that key (or the ignore list hides
    /// it).
    pub(crate) async fn get(
        &self,
        key: SessionKey,
    ) -> Result<Option<SessionSummary>, SessionsError> {
        let state = self.read(move |store| store.session(&key)).await?;
        // Before queueing the folder: see `list`.
        self.report_seen(state.iter().cloned().collect());
        refresh_worktrees(&state, &self.places);
        let ignore = self.ignore.matcher();
        Ok(state
            .as_ref()
            .and_then(|state| SessionSummary::visible(state, &self.places, &ignore)))
    }

    /// What posting a message to session `key` needs: its summary as Home shows it (whether its
    /// process runs as far as Nakama follows it), and the inbox socket and agent PID its events
    /// reported. `None` when there is no such session.
    pub(crate) async fn inbox(&self, key: SessionKey) -> Result<Option<Inbox>, SessionsError> {
        let state = self.read(move |store| store.session(&key)).await?;
        Ok(state.map(|state| Inbox {
            summary: SessionSummary::resolved(&state, &self.places),
            socket: state.facts().inbox_socket.get().cloned(),
            pid: state.facts().pid.get().copied(),
        }))
    }

    /// Sends every session again with the next change event, after the ignore list changed:
    /// visible ones as summaries, ignored ones under `hidden` (module docs). Does nothing before
    /// the change events have started.
    pub async fn refilter(&self) -> Result<(), SessionsError> {
        let states = self.states().await?;
        self.report_seen(states);
        self.tell(Change::Refilter);
        Ok(())
    }

    /// Saves what is left as the app exits, once the ingest server has stopped (so the change
    /// callback is gone), waiting at most `wait` in all. Whether it all was:
    ///
    /// 1. Waits for [`changes`]' task to end: it emits what is still queued, and the placements
    ///    those summaries make are queued for saving.
    /// 2. Waits for every queued placement to be saved ([`Places::flush`]).
    ///
    /// Folder answers have no queue: a resolver thread saves each as it finds it. One being read
    /// at exit is not waited for (its read may be on a mount that does not answer); it is read
    /// again at the next start, and only a folder deleted before then loses its answer.
    pub fn finish(&self, wait: Duration) -> bool {
        let deadline = std::time::Instant::now() + wait;
        let drained = self.drained.get().is_none_or(|drained| {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            // Disconnected: the task is gone (it panicked); nothing more will be queued.
            !matches!(
                drained
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .recv_timeout(remaining),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            )
        });
        let flushed = self
            .places
            .flush(deadline.saturating_duration_since(std::time::Instant::now()));
        drained && flushed
    }

    /// Hands states a command read to the change events, if they have started.
    fn report_seen(&self, states: Vec<SessionState>) {
        self.tell(Change::Seen(states));
    }

    /// Tells the change events, if they have started.
    fn tell(&self, change: Change) {
        if let Some(seen) = self.seen.get().and_then(mpsc::WeakUnboundedSender::upgrade) {
            let _ = seen.send(change);
        }
    }
}

/// A session as posting a message to it sees it ([`SessionReader::inbox`]).
#[derive(Debug, Clone)]
pub(crate) struct Inbox {
    /// The session's summary.
    pub summary: SessionSummary,
    /// The inbox socket its events reported.
    pub socket: Option<String>,
    /// The agent process's PID.
    pub pid: Option<u32>,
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

/// Marks a session read (PRD 03 FR-18b) through `through`: the `last_message_at` of the summary
/// you showed. Call it when the session's conversation opens, again whenever a newer message is
/// shown while it stays open, and for Mark read. A message newer than `through` (still arriving,
/// or not shown yet) stays Unread. Nothing is marked when `through` is `null`: there was no
/// message to read.
///
/// The session's new summary comes in the next `sessions_changed` when this changed whether it is
/// Unread, never otherwise, so calling it on every change cannot loop. Nothing changes for an
/// unknown session. Rejects with a `SessionsError` when sessions are unavailable or saving fails.
#[tauri::command]
#[specta::specta]
pub async fn mark_session_read(
    seen: State<'_, SeenSessions>,
    key: SessionKey,
    through: Option<Timestamp>,
) -> Result<(), SessionsError> {
    let Some(through) = through else {
        return Ok(());
    };
    seen.mark(key, seen_through(through, Timestamp::now()))
        .await
}

/// When a session counts as seen when you read it through the message at `through`, at `now`:
/// never later than now, so a message dated ahead by its producer is not read early.
fn seen_through(through: Timestamp, now: Timestamp) -> Timestamp {
    through.min(now)
}

/// Where the commands record that you saw a session: the ingest server's store thread
/// ([`SeenWriter`]), which owns the only writing connection. Kept in Tauri's state.
#[derive(Debug, Clone)]
pub struct SeenSessions(Option<SeenWriter>);

impl SeenSessions {
    /// Records through `writer`.
    #[must_use]
    pub const fn new(writer: SeenWriter) -> Self {
        Self(Some(writer))
    }

    /// For an app running without the ingest server: every call fails with
    /// [`SessionsError::Unavailable`].
    #[must_use]
    pub const fn unavailable() -> Self {
        Self(None)
    }

    /// Records that the session `key` was seen at `at`.
    async fn mark(&self, key: SessionKey, at: Timestamp) -> Result<(), SessionsError> {
        let writer = self.0.as_ref().ok_or(SessionsError::Unavailable)?;
        match writer.mark_seen(key, at).await {
            Ok(_) => Ok(()),
            Err(MarkSeenError::Closed) => Err(SessionsError::Unavailable),
            Err(error @ MarkSeenError::Store) => Err(SessionsError::Storage {
                message: error.to_string(),
            }),
        }
    }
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
    let ignore = Arc::clone(&reader.ignore);
    let summarize =
        move |state: &SessionState| SessionSummary::visible(state, &cache, &ignore.matcher());
    let indexed = Arc::clone(&places);
    let (drained, ended) = std::sync::mpsc::sync_channel(1);
    let _ = reader.drained.set(Mutex::new(ended));
    async_runtime::spawn(async move {
        coalesce::run(
            receiver,
            coalesce::INTERVAL,
            summarize,
            move |state: &SessionState| indexed.folders(state),
            emit,
            emit_removed,
        )
        .await;
        let _ = drained.try_send(());
    });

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
/// forgets the placements of sessions no longer stored (in memory, and every row on disk, of any
/// format), and the saved answers of folders no stored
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
    // Both taken before the store is read (see above). The rows on disk include those this build
    // does not load (written by a newer Nakama), which only this pass can drop.
    let mut placed: Vec<SessionKey> = reader.places.joined().keys().cloned().collect();
    let rows = Arc::clone(&memory);
    if let Ok(saved) = async_runtime::spawn_blocking(move || rows.placements()).await {
        for (session, _) in saved {
            if let Ok(key) = serde_json::from_str::<SessionKey>(&session)
                && !placed.contains(&key)
            {
                placed.push(key);
            }
        }
    }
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
