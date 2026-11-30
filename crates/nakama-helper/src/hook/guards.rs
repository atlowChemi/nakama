//! Which tool ran the hook, and which of its environment the helper may trust (PRD 04 FR-12 to
//! FR-15, spec question Q28).
//!
//! Nakama's hooks live in `~/.claude/settings.json`, so more than Claude Code runs them: other
//! agents import that file, and every process a Claude Code session starts (a `claude -p`, another
//! agent, a background session) inherits the session's environment. Every run is reported (FR-12);
//! this module decides what it is reported as, from the environment alone. It reads a few
//! variables and, only for a run it cannot place otherwise, the agent's executable path and name
//! ([`nakama_proc`], one system call each). It never starts a process.
//!
//! **Claude Code's own run.** Claude Code sets `CLAUDE_PID` to its own PID and
//! `CLAUDE_CODE_SESSION_ID` to its session's id for every hook command it starts. A run is the
//! agent's own when either says so:
//!
//! - `CLAUDE_PID` is the helper's parent: the installed guard `exec`s the helper, so Claude Code
//!   is its parent (FR-5). ING-P1 found `PPID` equal to `CLAUDE_PID` in all 160 hook runs it
//!   recorded, in Desktop and in a terminal.
//! - `CLAUDE_CODE_SESSION_ID` is the payload's `session_id`: the variables were set for this very
//!   session, even when something between Claude Code and the helper (a hook command that does
//!   not `exec`) is the parent. The agent is then `CLAUDE_PID`, not that wrapper.
//!
//! A process started from a session's shell keeps that session's `CLAUDE_PID` and
//! `CLAUDE_CODE_SESSION_ID`, which name neither its own PID nor its own session, so whatever it
//! runs is told apart from the session itself.
//!
//! **What a run is reported as** ([`origin`]), in this order:
//!
//! 1. The agent's own run: Claude Code, or a Claude Code background job when `CLAUDE_JOB_DIR` is
//!    set (Claude Code sets it in each background session).
//! 2. One of [`KNOWN_AGENTS`] by its hook markers: that agent, under its own name.
//! 3. No `CLAUDE_PID` at all, and `CLAUDE_CODE_ENTRYPOINT` set: Claude Code, from a version
//!    without `CLAUDE_PID` or an environment a scrub cut down (FR-15). Every hook run ING-P1
//!    recorded had the entry point (`cli` or `claude-desktop`).
//! 4. Otherwise the agent's executable ([`is_claude_code`]): Claude Code's is Claude Code, and
//!    anything else is an unknown tool named by its process name (FR-13), never Claude Code.
//!
//! **Its PID** is the helper's parent, read before anything else, or `CLAUDE_PID` for an own run
//! through a wrapper (above). A helper whose parent is already `launchd` (PID 1), because the agent
//! exited before the helper started, is still placed by its session id when that is set. With no
//! session id, it takes `CLAUDE_PID` as its parent, unless another agent's markers are set. A
//! session id that is not the payload's means the variables were inherited, so `CLAUDE_PID` is
//! another session's agent and is never taken: that session's inbox socket must not be attached.
//!
//! **What travels with it.** A Claude Code run (1, 3, 4) forwards the project folder, the host
//! session id and title, and the inbox socket, each only if set. Another agent or an unknown tool
//! forwards none of Claude Code's variables, since any it has were inherited from a Claude Code
//! session; it forwards its own project folder where it names one. A run started from a Claude
//! Code session's shell (its `CLAUDE_PID` names another process) names that session as its
//! `parent_session` (`CLAUDE_CODE_SESSION_ID`).
//!
//! **Background jobs are not tied to their dispatcher yet.** No capture has recorded a background
//! job's environment, and `CLAUDE_CODE_SESSION_ID` there would name the job's own session, or a
//! stale one: a wrong link is worse than none. `CLAUDE_JOB_DIR` is also inherited by the job's
//! shell commands, so a `claude -p` that a background job runs is reported as a background job
//! too: it is background work of that job, but not the job itself.
//!
//! **The inbox socket** (FR-14) is trusted only when it belongs to the agent: Claude Code names it
//! after the PID of the process that owns it (`<dir>/<pid>.sock`, seen in Desktop's bundled
//! Claude Code and a terminal one), so a socket path whose name is not the agent's PID was
//! inherited and is dropped. A path in any other form is dropped too: a reply sent to the wrong
//! session is worse than none.
//!
//! **Nothing is skipped** (Q28): `claude -p`, SDK runs, CI, `CLAUDE_CODE_SIMPLE` and nested
//! sessions are reported like any Claude Code run. A nested Claude Code session sets its own
//! `CLAUDE_PID`, so it stays Claude Code here; whether it is its host session's own is the
//! backend's call, from `SessionStart`'s `source` (PRD 03 FR-13b).

use nakama_schema::{ReportingTool, SessionKey, Source};

use super::desktop;

/// Claude Code's own PID, set for every hook command it starts.
const CLAUDE_PID_ENV: &str = "CLAUDE_PID";

/// How Claude Code was started (`cli`, `claude-desktop`, …). Set by Claude Code in its own
/// environment, so processes it starts inherit it.
const ENTRYPOINT_ENV: &str = "CLAUDE_CODE_ENTRYPOINT";

/// The id of the Claude Code session whose process set it, for hooks and shell commands.
const SESSION_ID_ENV: &str = "CLAUDE_CODE_SESSION_ID";

/// The session's project folder (PRD 04 FR-5a): the directory Claude Code was started in. Unlike
/// the payload's `cwd`, it does not follow the shell when the session runs `cd`.
const PROJECT_DIR_ENV: &str = "CLAUDE_PROJECT_DIR";

/// Set in Claude Code background sessions (PRD 04 FR-13).
const BACKGROUND_JOB_ENV: &str = "CLAUDE_JOB_DIR";

/// The session's inbox socket path (PRD 04 FR-6). `CLAUDE_CODE_MESSAGING_TOKEN`, its companion,
/// is never read.
const INBOX_SOCKET_ENV: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

/// Claude Code's executable name, and the folder its native installer keeps versions under.
const CLAUDE: &str = "claude";

/// `launchd`'s PID: the parent of a process whose parent has exited.
const LAUNCHD: u32 = 1;

/// An agent that imports Claude Code's hooks, told apart by variables it sets for its hook
/// commands.
#[derive(Debug)]
pub struct KnownAgent {
    /// The name it is reported under.
    pub name: &'static str,
    /// Any one of these, set and not empty, marks a hook run by this agent.
    pub markers: &'static [&'static str],
    /// The variable holding its project folder, if it sets one.
    pub project_dir: Option<&'static str>,
}

/// Other agents that run hooks from `~/.claude/settings.json`, by the variables their
/// documentation says they set for every hook command. None of these was seen in a capture yet.
///
/// - Grok Build: `GROK_HOOK_EVENT`, `GROK_HOOK_NAME`, `GROK_SESSION_ID` and `GROK_WORKSPACE_ROOT`.
///   Its payload is camelCase (`sessionId`), which [`super::payload`] also reads.
/// - Devin CLI: `DEVIN_PROJECT_DIR`.
/// - Cursor: `CURSOR_PROJECT_DIR` (with `CLAUDE_PROJECT_DIR` as an alias, which is why markers
///   come before the Claude Code fallbacks).
///
/// Only variables a hook command gets are markers, not ones an app's terminal sets, so an agent
/// started in that app's terminal is not mistaken for it.
pub const KNOWN_AGENTS: [KnownAgent; 3] = [
    KnownAgent {
        name: "Grok",
        markers: &["GROK_HOOK_EVENT", "GROK_SESSION_ID"],
        project_dir: Some("GROK_WORKSPACE_ROOT"),
    },
    KnownAgent {
        name: "Devin",
        markers: &["DEVIN_PROJECT_DIR"],
        project_dir: Some("DEVIN_PROJECT_DIR"),
    },
    KnownAgent {
        name: "Cursor",
        markers: &["CURSOR_PROJECT_DIR"],
        project_dir: Some("CURSOR_PROJECT_DIR"),
    },
];

/// The agent process, as the process table describes it: read only for a run the environment
/// does not place.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Process {
    /// Its process name.
    pub name: Option<String>,
    /// Its executable path.
    pub path: Option<String>,
}

impl Process {
    /// Process `pid`, from the process table ([`nakama_proc`]): its short info, which the kernel
    /// gives for a process of any user, root included.
    pub fn of(pid: u32) -> Self {
        Self {
            name: nakama_proc::short_info(pid).map(|info| info.name),
            path: nakama_proc::path(pid),
        }
    }
}

/// What a hook run is reported as, and the environment it forwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The tool that ran the hook.
    pub tool: ReportingTool,
    /// The agent's PID (PRD 04 FR-5).
    pub pid: u32,
    /// The session's project folder.
    pub project_dir: Option<String>,
    /// Desktop's session id for the agent ([`desktop`]).
    pub host_session_id: Option<String>,
    /// Desktop's title for the session ([`desktop`]), already cut.
    pub host_title: Option<String>,
    /// The session that started this one: the Claude Code session whose shell ran it.
    pub parent_session: Option<SessionKey>,
    /// The session's inbox socket, only when it belongs to the agent (FR-14).
    pub inbox_socket: Option<String>,
}

/// Places one hook run.
///
/// - `var` reads an environment variable: `None` when unset, empty or not UTF-8.
/// - `parent` is the helper's parent PID, read when the helper started.
/// - `session_id` is the payload's session id.
/// - `process` reads a process from the process table; it is called at most once, only when the
///   environment does not say what ran the hook.
pub fn origin(
    var: impl Fn(&str) -> Option<String>,
    parent: u32,
    session_id: Option<&str>,
    process: impl FnOnce(u32) -> Process,
) -> Origin {
    let claude_pid_var = var(CLAUDE_PID_ENV);
    let claude_pid = claude_pid_var.as_deref().and_then(parse_pid);
    let env_session = var(SESSION_ID_ENV);
    let known = KNOWN_AGENTS
        .iter()
        .find(|agent| agent.markers.iter().any(|marker| var(marker).is_some()));
    // The agent exited before the helper read its parent: the environment still names it.
    let parent = match claude_pid {
        // A session id in the environment that is not the payload's marks the variables as
        // inherited (an own run's is the payload's, placed by the session id below), so
        // `CLAUDE_PID` is another session's and never taken.
        Some(claude_pid) if parent == LAUNCHD && known.is_none() && env_session.is_none() => {
            claude_pid
        }
        _ => parent,
    };

    if claude_pid == Some(parent) {
        return claude_code(&var, parent);
    }
    if env_session.is_some() && env_session.as_deref() == session_id {
        // Claude Code set these variables for this session; a wrapper stands between it and the
        // helper. The agent is the process that set them.
        return claude_code(&var, claude_pid.unwrap_or(parent));
    }

    // Not the agent's own run: a Claude Code session's variables reached it by inheritance, and
    // name that session, never this one (that would have been its own run, above).
    let started_by = claude_pid.and(env_session).map(|id| SessionKey {
        source: Source::ClaudeCode,
        id,
    });
    if let Some(agent) = known {
        return Origin {
            tool: ReportingTool::OtherAgent {
                name: agent.name.to_owned(),
            },
            pid: parent,
            project_dir: agent.project_dir.and_then(&var),
            host_session_id: None,
            host_title: None,
            parent_session: started_by,
            inbox_socket: None,
        };
    }
    if claude_pid_var.is_none() && var(ENTRYPOINT_ENV).is_some() {
        return claude_code(&var, parent);
    }
    let agent = process(parent);
    if is_claude_code(&agent) {
        return claude_code(&var, parent);
    }
    Origin {
        tool: ReportingTool::Unknown {
            process_name: agent.name,
        },
        pid: parent,
        // Without `CLAUDE_PID`, nothing marks this folder as inherited: an importer may set it
        // for Claude Code's hooks, as Cursor does.
        project_dir: claude_pid_var
            .is_none()
            .then(|| var(PROJECT_DIR_ENV))
            .flatten(),
        host_session_id: None,
        host_title: None,
        parent_session: started_by,
        inbox_socket: None,
    }
}

/// A Claude Code run whose agent is `pid`: a background job when [`BACKGROUND_JOB_ENV`] is set,
/// with its environment.
fn claude_code(var: &impl Fn(&str) -> Option<String>, pid: u32) -> Origin {
    Origin {
        tool: if var(BACKGROUND_JOB_ENV).is_some() {
            ReportingTool::ClaudeCodeBackgroundJob
        } else {
            ReportingTool::ClaudeCode
        },
        pid,
        project_dir: var(PROJECT_DIR_ENV),
        host_session_id: desktop::host_session_id(var(desktop::HOST_SESSION_ID_ENV)),
        host_title: desktop::host_title(var(desktop::HOST_TITLE_ENV)),
        parent_session: None,
        inbox_socket: var(INBOX_SOCKET_ENV).filter(|path| socket_owner(path) == Some(pid)),
    }
}

/// Whether the agent runs Claude Code's executable, by its path:
///
/// - named `claude`: a CLI on the `PATH`, or Desktop's bundled
///   `…/claude.app/Contents/MacOS/claude`;
/// - `…/claude/versions/<version>`: the native installer's, whose process name is the version.
///
/// Claude Code installed with npm runs as `node` and is not recognized: rule 3 still finds it
/// while its entry point is set. Without a path, only the process name `claude` counts.
fn is_claude_code(process: &Process) -> bool {
    let Some(path) = process.path.as_deref() else {
        return process.name.as_deref() == Some(CLAUDE);
    };
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    if file == CLAUDE {
        return true;
    }
    parts.next() == Some("versions") && parts.next() == Some(CLAUDE) && is_version(file)
}

/// A release version: two or more dot-separated numbers, and an optional `-` suffix of letters,
/// digits and dots, such as `2.1.332` or `2.2.0-beta.1`.
fn is_version(text: &str) -> bool {
    let (numbers, suffix) = match text.split_once('-') {
        Some((_, "")) => return false,
        Some((numbers, suffix)) => (numbers, suffix),
        None => (text, ""),
    };
    let mut count = 0;
    for number in numbers.split('.') {
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    count >= 2
        && suffix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
}

/// The PID an inbox socket is named after: `<dir>/<pid>.sock`. `None` for any other form.
fn socket_owner(path: &str) -> Option<u32> {
    let name = path.rsplit('/').next()?;
    parse_pid(name.strip_suffix(".sock")?)
}

/// A PID written as plain decimal digits, as Claude Code writes it. Anything else, a sign or
/// spaces included, is `None`.
fn parse_pid(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&pid| pid > 0)
}

#[cfg(test)]
mod tests;
