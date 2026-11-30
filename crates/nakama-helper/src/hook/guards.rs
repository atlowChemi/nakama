//! Which tool ran the hook, and which of its environment the helper may trust (PRD 04 FR-12 to
//! FR-15, spec question Q28).
//!
//! Nakama's hooks live in `~/.claude/settings.json`, so more than Claude Code runs them: other
//! agents import that file, and every process a Claude Code session starts (a `claude -p`, another
//! agent, a background session) inherits the session's environment. Every run is reported (FR-12);
//! this module decides what it is reported as, from the environment alone. It reads a few
//! variables and, only for a run it cannot place otherwise, the agent's process name
//! ([`super::process_name`]). It never starts a process, so it adds no time to the hook.
//!
//! **Claude Code's own run.** Claude Code sets `CLAUDE_PID` to its own PID for every hook command
//! it starts, and the helper's parent is the agent (FR-5). When the two match, the `CLAUDE_*`
//! variables were set for this run, not inherited: ING-P1 found `PPID` equal to `CLAUDE_PID` in
//! all 160 hook runs it recorded, in Desktop and in a terminal. A process started from a session's
//! shell keeps that session's `CLAUDE_PID`, which is never its own PID, so whatever it runs is told
//! apart from the session itself.
//!
//! **What a run is reported as** ([`origin`]), in this order:
//!
//! 1. `CLAUDE_PID` is the agent: Claude Code, or a Claude Code background job when `CLAUDE_JOB_DIR`
//!    is set (Claude Code sets it in each background session; its shell commands inherit it).
//! 2. One of [`KNOWN_AGENTS`] by its hook markers: that agent, under its own name.
//! 3. No `CLAUDE_PID` at all, and `CLAUDE_CODE_ENTRYPOINT` set: Claude Code, from a version
//!    without `CLAUDE_PID` or an environment a scrub cut down (FR-15). Every hook run ING-P1
//!    recorded had the entry point (`cli` or `claude-desktop`).
//! 4. Otherwise the agent's process name: `claude` is Claude Code, and anything else is an
//!    unknown tool with that name (FR-13), never Claude Code.
//!
//! **What travels with it.** A Claude Code run (1, 3, 4) forwards the project folder, the host
//! session id and title, and the inbox socket, each only if set. Another agent or an unknown tool
//! forwards none of Claude Code's variables, since any it has were inherited from a Claude Code
//! session; it forwards its own project folder where it names one. A run started from a Claude
//! Code session's shell (its `CLAUDE_PID` is set but is not the agent) names that session as its
//! `parent_session` (`CLAUDE_CODE_SESSION_ID`), and so does a background job whose
//! `CLAUDE_CODE_SESSION_ID` is not its own session.
//!
//! **The inbox socket** (FR-14) is trusted only when it belongs to the agent: Claude Code names it
//! after the PID of the process that owns it (`<dir>/<pid>.sock`, seen in Desktop's bundled
//! Claude Code), so a socket path whose name is not the agent's PID was inherited and is dropped.
//! A path in any other form is dropped too: a reply sent to the wrong session is worse than none.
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

/// Claude Code's process name, for a run that sets none of its variables.
const CLAUDE_PROCESS_NAME: &str = "claude";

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

/// What a hook run is reported as, and the environment it forwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The tool that ran the hook.
    pub tool: ReportingTool,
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
/// - `agent_pid` is the helper's parent (FR-5).
/// - `session_id` is the payload's session id.
/// - `process_name` reads a process's name; it is called at most once, only when the environment
///   does not say what ran the hook.
pub fn origin(
    var: impl Fn(&str) -> Option<String>,
    agent_pid: u32,
    session_id: Option<&str>,
    process_name: impl FnOnce(u32) -> Option<String>,
) -> Origin {
    let claude_pid = var(CLAUDE_PID_ENV);
    let own = claude_pid.as_deref().and_then(parse_pid) == Some(agent_pid);
    // The Claude Code session whose shell started this process, when the run is not that
    // session's own: its variables reached the agent by inheritance.
    let started_by = (claude_pid.is_some() && !own)
        .then(|| var(SESSION_ID_ENV))
        .flatten()
        .filter(|id| Some(id.as_str()) != session_id)
        .map(claude_code_session);

    if own {
        return claude_code(&var, agent_pid, session_id);
    }
    if let Some(agent) = KNOWN_AGENTS
        .iter()
        .find(|agent| agent.markers.iter().any(|marker| var(marker).is_some()))
    {
        return Origin {
            tool: ReportingTool::OtherAgent {
                name: agent.name.to_owned(),
            },
            project_dir: agent.project_dir.and_then(&var),
            host_session_id: None,
            host_title: None,
            parent_session: started_by,
            inbox_socket: None,
        };
    }
    if claude_pid.is_none() && var(ENTRYPOINT_ENV).is_some() {
        return claude_code(&var, agent_pid, session_id);
    }
    match process_name(agent_pid) {
        Some(name) if name == CLAUDE_PROCESS_NAME => claude_code(&var, agent_pid, session_id),
        process_name => Origin {
            tool: ReportingTool::Unknown { process_name },
            // Without `CLAUDE_PID`, nothing marks this folder as inherited: an importer may set
            // it for Claude Code's hooks, as Cursor does.
            project_dir: claude_pid.is_none().then(|| var(PROJECT_DIR_ENV)).flatten(),
            host_session_id: None,
            host_title: None,
            parent_session: started_by,
            inbox_socket: None,
        },
    }
}

/// A Claude Code run: a background job when [`BACKGROUND_JOB_ENV`] is set, with its environment.
fn claude_code(
    var: &impl Fn(&str) -> Option<String>,
    agent_pid: u32,
    session_id: Option<&str>,
) -> Origin {
    let background = var(BACKGROUND_JOB_ENV).is_some();
    Origin {
        tool: if background {
            ReportingTool::ClaudeCodeBackgroundJob
        } else {
            ReportingTool::ClaudeCode
        },
        project_dir: var(PROJECT_DIR_ENV),
        host_session_id: desktop::host_session_id(var(desktop::HOST_SESSION_ID_ENV)),
        host_title: desktop::host_title(var(desktop::HOST_TITLE_ENV)),
        // A background job's dispatcher, when the job's environment still names it. Claude Code
        // sets its own session id for its hooks, so this is `None` unless the job kept the
        // dispatcher's (not seen in a capture yet).
        parent_session: background
            .then(|| var(SESSION_ID_ENV))
            .flatten()
            .filter(|id| Some(id.as_str()) != session_id)
            .map(claude_code_session),
        inbox_socket: var(INBOX_SOCKET_ENV).filter(|path| socket_owner(path) == Some(agent_pid)),
    }
}

/// A Claude Code session's key.
fn claude_code_session(id: String) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id,
    }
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
