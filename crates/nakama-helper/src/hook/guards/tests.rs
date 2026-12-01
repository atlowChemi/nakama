//! Fixture environments for each case the guards tell apart (PRD 04 FR-12 to FR-15).
//!
//! The Claude Code environments follow what the HKH-P1 capture recorded for hook runs
//! (`docs/probes/fixtures/hkh-p1/`): `CLAUDE_CODE_ENTRYPOINT` `claude-desktop` with a host session
//! id in Desktop, `cli` without one in a terminal, and `CLAUDE_PID` equal to the hook's parent.
//! The other agents' environments follow their documentation; none was captured yet. Every value
//! is a placeholder.

use std::cell::Cell;
use std::collections::HashMap;

use super::*;

/// The agent: the helper's parent.
const AGENT: u32 = 4242;
/// A Claude Code session whose shell started the agent.
const OUTER: u32 = 1717;
/// A shell between Claude Code and the helper: a hook command that does not `exec`.
const WRAPPER: u32 = 5151;
const SESSION: &str = "00000000-0000-4000-8000-000000000001";
const OUTER_SESSION: &str = "00000000-0000-4000-8000-000000000009";
const HOST: &str = "local_00000000-0000-4000-a000-000000000001";

/// An environment: a variable reads as `None` when unset or empty, as the helper reads it.
fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let vars: HashMap<String, String> = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| vars.get(name).filter(|value| !value.is_empty()).cloned()
}

/// Places a run whose parent is [`AGENT`] and whose process must not be read.
fn place(vars: &[(&str, &str)]) -> Origin {
    place_from(vars, AGENT)
}

/// Places a run whose parent is `parent` and whose process must not be read.
fn place_from(vars: &[(&str, &str)], parent: u32) -> Origin {
    origin(env(vars), parent, Some(SESSION), |_| {
        panic!("the environment says what ran the hook; the process table is not read")
    })
}

/// Places a run whose parent, [`AGENT`], is `process`; says whether the process was read.
fn place_process(vars: &[(&str, &str)], process: &Process) -> (Origin, bool) {
    let asked = Cell::new(false);
    let origin = origin(env(vars), AGENT, Some(SESSION), |pid| {
        assert_eq!(pid, AGENT);
        asked.set(true);
        process.clone()
    });
    (origin, asked.get())
}

/// A process with this name and executable path.
fn process(name: Option<&str>, path: Option<&str>) -> Process {
    Process {
        name: name.map(str::to_owned),
        path: path.map(str::to_owned),
    }
}

/// An agent nothing names: an executable that is not Claude Code's.
fn acme() -> Process {
    process(Some("acme-agent"), Some("/opt/acme/bin/acme-agent"))
}

fn other(name: &str) -> ReportingTool {
    ReportingTool::OtherAgent {
        name: name.to_owned(),
    }
}

fn unknown(name: &str) -> ReportingTool {
    ReportingTool::Unknown {
        process_name: Some(name.to_owned()),
    }
}

fn session(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

fn socket(pid: u32) -> String {
    format!("/tmp/cc-socks/{pid}.sock")
}

/// A Claude Desktop session's own hook run, as HKH-P1 recorded it.
fn desktop() -> Vec<(&'static str, String)> {
    vec![
        ("CLAUDE_PID", AGENT.to_string()),
        ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop".into()),
        ("CLAUDE_CODE_HOST_SESSION_ID", HOST.into()),
        ("CLAUDE_CODE_SESSION_ID", SESSION.into()),
        ("CLAUDE_PROJECT_DIR", "/work/project".into()),
        ("CLAUDE_CODE_MESSAGING_SOCKET", socket(AGENT)),
        // Set by Desktop, and changes nothing here.
        ("CLAUDE_CODE_SIMPLE", "0".into()),
    ]
}

/// The environment a process started from a Desktop session's shell inherits from it.
fn inherited_from_desktop() -> Vec<(&'static str, String)> {
    vec![
        ("CLAUDECODE", "1".into()),
        ("CLAUDE_PID", OUTER.to_string()),
        ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop".into()),
        ("CLAUDE_CODE_HOST_SESSION_ID", HOST.into()),
        ("CLAUDE_CODE_SESSION_NAME", "Outer title".into()),
        ("CLAUDE_CODE_SESSION_ID", OUTER_SESSION.into()),
        ("CLAUDE_PROJECT_DIR", "/work/outer".into()),
        ("CLAUDE_CODE_MESSAGING_SOCKET", socket(OUTER)),
    ]
}

fn with(
    mut vars: Vec<(&'static str, String)>,
    more: &[(&'static str, &str)],
) -> Vec<(&'static str, String)> {
    for (name, value) in more {
        vars.retain(|(existing, _)| existing != name);
        vars.push((name, (*value).to_owned()));
    }
    vars
}

fn borrowed<'a>(vars: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    vars.iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect()
}

/// The Desktop session's own origin.
fn desktop_origin() -> Origin {
    Origin {
        tool: ReportingTool::ClaudeCode,
        pid: AGENT,
        project_dir: Some("/work/project".into()),
        host_session_id: Some(HOST.into()),
        host_title: None,
        parent_session: None,
        inbox_socket: Some(socket(AGENT)),
    }
}

#[test]
fn a_desktop_session_is_claude_code_with_its_environment() {
    assert_eq!(place(&borrowed(&desktop())), desktop_origin());
}

#[test]
fn a_terminal_session_is_claude_code() {
    let vars = [
        ("CLAUDE_PID", "4242"),
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ("CLAUDE_PROJECT_DIR", "/work/project"),
        ("CI", "true"),
    ];
    let origin = place(&vars);
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.project_dir.as_deref(), Some("/work/project"));
    assert_eq!(origin.host_session_id, None);
    assert_eq!(origin.inbox_socket, None);
}

#[test]
fn a_run_through_a_wrapper_is_still_the_agents_own() {
    // A hook command that does not `exec` (`sh -c '…; :'`): the shell is the helper's parent, but
    // the variables name this very session, so the agent is `CLAUDE_PID`.
    assert_eq!(place_from(&borrowed(&desktop()), WRAPPER), desktop_origin());

    // A wrapper with no `CLAUDE_PID` to name the agent: still Claude Code, with the wrapper's PID.
    let vars = with(desktop(), &[("CLAUDE_PID", "")]);
    let origin = place_from(&borrowed(&vars), WRAPPER);
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.pid, WRAPPER);
    assert_eq!(origin.host_session_id.as_deref(), Some(HOST));
    // The socket is named after a PID that is not the wrapper's.
    assert_eq!(origin.inbox_socket, None);
}

#[test]
fn an_orphaned_hook_still_reports_its_agent() {
    // The agent exited before the helper read its parent, so `launchd` adopted the helper.
    assert_eq!(place_from(&borrowed(&desktop()), 1), desktop_origin());
    // Without the session id, `CLAUDE_PID` alone names it.
    let vars = with(desktop(), &[("CLAUDE_CODE_SESSION_ID", "")]);
    assert_eq!(place_from(&borrowed(&vars), 1), desktop_origin());

    // Another agent's markers are set: `CLAUDE_PID` is not its PID, so it is not taken.
    let vars = with(
        inherited_from_desktop(),
        &[("DEVIN_PROJECT_DIR", "/work/devin")],
    );
    let origin = place_from(&borrowed(&vars), 1);
    assert_eq!(origin.tool, other("Devin"));
    assert_eq!(origin.pid, 1);
}

#[test]
fn an_orphaned_tool_started_from_a_session_never_takes_its_agent() {
    // An unknown tool started from a Desktop session's shell, adopted by `launchd` before it read
    // its parent: `CLAUDE_PID` and the socket are the outer session's, and its session id is not
    // the payload's.
    let asked = Cell::new(false);
    let origin = origin(
        env(&borrowed(&inherited_from_desktop())),
        1,
        Some(SESSION),
        |pid| {
            assert_eq!(pid, 1);
            asked.set(true);
            Process::default()
        },
    );
    assert!(asked.get());
    assert_eq!(
        origin,
        Origin {
            tool: ReportingTool::Unknown { process_name: None },
            pid: 1,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: Some(session(OUTER_SESSION)),
            inbox_socket: None,
        }
    );
}

#[test]
fn a_session_is_never_its_own_parent() {
    // `CLAUDE_PID` is not the parent, but the session id is the payload's: its own run, never a
    // run started from itself.
    let vars = with(desktop(), &[("CLAUDE_PID", &OUTER.to_string())]);
    let origin = place(&borrowed(&vars));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.pid, OUTER);
    assert_eq!(origin.parent_session, None);
}

#[test]
fn a_background_job_is_labelled_but_not_tied_to_a_dispatcher() {
    let job = with(
        desktop(),
        &[("CLAUDE_JOB_DIR", "/home/user/.claude/jobs/job-1")],
    );
    let origin = place(&borrowed(&job));
    assert_eq!(origin.tool, ReportingTool::ClaudeCodeBackgroundJob);
    assert_eq!(origin.parent_session, None);

    // Its environment names another session: no capture says it is the dispatcher, so no link.
    let other_session = with(job.clone(), &[("CLAUDE_CODE_SESSION_ID", OUTER_SESSION)]);
    let origin = place(&borrowed(&other_session));
    assert_eq!(origin.tool, ReportingTool::ClaudeCodeBackgroundJob);
    assert_eq!(origin.parent_session, None);

    // An empty job folder is no job.
    let empty = with(desktop(), &[("CLAUDE_JOB_DIR", "")]);
    assert_eq!(place(&borrowed(&empty)).tool, ReportingTool::ClaudeCode);
}

#[test]
fn a_claude_code_run_from_a_background_jobs_shell_is_labelled_a_background_job() {
    // Known limitation: `CLAUDE_JOB_DIR` is inherited, so a `claude -p` a job runs is reported as
    // background work too.
    let nested = with(
        inherited_from_desktop(),
        &[
            ("CLAUDE_JOB_DIR", "/home/user/.claude/jobs/job-1"),
            ("CLAUDE_PID", "4242"),
            ("CLAUDE_CODE_SESSION_ID", SESSION),
        ],
    );
    assert_eq!(
        place(&borrowed(&nested)).tool,
        ReportingTool::ClaudeCodeBackgroundJob
    );
}

#[test]
fn each_known_importer_is_labelled_by_name() {
    for (vars, name, project_dir) in [
        (
            vec![
                ("GROK_HOOK_EVENT", "PreToolUse"),
                ("GROK_HOOK_NAME", "nakama"),
                ("GROK_SESSION_ID", "grok-session"),
                ("GROK_WORKSPACE_ROOT", "/work/grok"),
            ],
            "Grok",
            Some("/work/grok"),
        ),
        (vec![("GROK_SESSION_ID", "grok-session")], "Grok", None),
        (
            vec![("DEVIN_PROJECT_DIR", "/work/devin")],
            "Devin",
            Some("/work/devin"),
        ),
        (
            // Cursor also sets Claude Code's project folder variable for the hooks it imports.
            vec![
                ("CURSOR_PROJECT_DIR", "/work/cursor"),
                ("CLAUDE_PROJECT_DIR", "/work/cursor"),
            ],
            "Cursor",
            Some("/work/cursor"),
        ),
    ] {
        assert_eq!(
            place(&vars),
            Origin {
                tool: other(name),
                pid: AGENT,
                project_dir: project_dir.map(str::to_owned),
                host_session_id: None,
                host_title: None,
                parent_session: None,
                inbox_socket: None,
            },
            "{name}"
        );
    }
}

#[test]
fn an_importer_marker_wins_over_an_inherited_entry_point() {
    // An importer started from an old Claude Code's shell (no `CLAUDE_PID`): the entry point is
    // inherited, the marker is the importer's own.
    let vars = [
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ("DEVIN_PROJECT_DIR", "/work/devin"),
    ];
    assert_eq!(place(&vars).tool, other("Devin"));
}

#[test]
fn an_importer_started_from_a_claude_code_session_is_still_itself() {
    let vars = with(
        inherited_from_desktop(),
        &[("DEVIN_PROJECT_DIR", "/work/devin")],
    );
    assert_eq!(
        place(&borrowed(&vars)),
        Origin {
            tool: other("Devin"),
            pid: AGENT,
            project_dir: Some("/work/devin".into()),
            // Desktop's host id, title and inbox are the outer session's, never this agent's.
            host_session_id: None,
            host_title: None,
            parent_session: Some(session(OUTER_SESSION)),
            inbox_socket: None,
        }
    );
}

#[test]
fn a_claude_code_session_started_inside_an_importer_is_claude_code() {
    // Its own `CLAUDE_PID` wins over markers an importer left in the environment.
    let vars = with(
        desktop(),
        &[
            ("GROK_SESSION_ID", "grok-session"),
            ("DEVIN_PROJECT_DIR", "/x"),
        ],
    );
    assert_eq!(place(&borrowed(&vars)).tool, ReportingTool::ClaudeCode);
}

#[test]
fn an_unknown_importer_is_labelled_by_process_name() {
    let (origin, asked) = place_process(&[], &acme());
    assert!(asked);
    assert_eq!(
        origin,
        Origin {
            tool: unknown("acme-agent"),
            pid: AGENT,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
        }
    );

    // Its process cannot be read: still unknown, never Claude Code.
    let (origin, _) = place_process(&[], &Process::default());
    assert_eq!(origin.tool, ReportingTool::Unknown { process_name: None });

    // It sets Claude Code's project folder for the hooks it imports, and nothing says it was
    // inherited.
    let (origin, _) = place_process(&[("CLAUDE_PROJECT_DIR", "/work/acme")], &acme());
    assert_eq!(origin.project_dir.as_deref(), Some("/work/acme"));
}

#[test]
fn an_unknown_importer_started_from_a_claude_code_session_forwards_nothing_inherited() {
    let (origin, asked) = place_process(&borrowed(&inherited_from_desktop()), &acme());
    assert!(asked);
    assert_eq!(
        origin,
        Origin {
            tool: unknown("acme-agent"),
            pid: AGENT,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: Some(session(OUTER_SESSION)),
            inbox_socket: None,
        }
    );
}

#[test]
fn claude_codes_executable_is_claude_code() {
    for (name, path, claude_code) in [
        // Desktop's bundled Claude Code.
        (
            Some("claude"),
            Some(
                "/Applications/Claude.app/Contents/Resources/claude-code/claude.app/Contents/MacOS/claude",
            ),
            true,
        ),
        // The native installer's: the process name is the version.
        (
            Some("2.1.332"),
            Some("/home/user/.local/share/claude/versions/2.1.332"),
            true,
        ),
        (
            Some("2.2.0-beta.1"),
            Some("/home/user/.local/share/claude/versions/2.2.0-beta.1"),
            true,
        ),
        (Some("claude"), Some("/opt/homebrew/bin/claude"), true),
        // npm's: Node.js runs it.
        (Some("node"), Some("/opt/homebrew/bin/node"), false),
        // Near misses.
        (Some("claude-foo"), Some("/usr/local/bin/claude-foo"), false),
        (Some("claude"), Some("/usr/local/bin/claude-foo"), false),
        (Some("xclaude"), Some("/usr/local/bin/xclaude"), false),
        (
            Some("latest"),
            Some("/home/user/.local/share/claude/versions/latest"),
            false,
        ),
        (
            Some("2"),
            Some("/home/user/.local/share/claude/versions/2"),
            false,
        ),
        (
            Some("2..1"),
            Some("/home/user/.local/share/claude/versions/2..1"),
            false,
        ),
        (
            Some("v2.1.332"),
            Some("/home/user/.local/share/claude/versions/v2.1.332"),
            false,
        ),
        (
            Some("2.1.332-"),
            Some("/home/user/.local/share/claude/versions/2.1.332-"),
            false,
        ),
        (
            Some("2.1.332"),
            Some("/home/user/.local/share/notclaude/versions/2.1.332"),
            false,
        ),
        (
            Some("2.1.332"),
            Some("/home/user/.local/share/claude/version/2.1.332"),
            false,
        ),
        (Some("2.1.332"), Some("2.1.332"), false),
        // No path: only the name `claude` counts.
        (Some("claude"), None, true),
        (Some("claude-foo"), None, false),
        (Some("my-claude"), None, false),
        (Some("2.1.332"), None, false),
    ] {
        let (origin, asked) = place_process(&[], &process(name, path));
        assert!(asked);
        let expected = if claude_code {
            ReportingTool::ClaudeCode
        } else {
            unknown(name.unwrap())
        };
        assert_eq!(origin.tool, expected, "{name:?} {path:?}");
    }
}

#[test]
fn an_inherited_socket_path_is_dropped() {
    // A nested Claude Code session (a `claude -p` in a Desktop session's shell) sets its own
    // `CLAUDE_PID` and session id, but kept the outer session's inbox socket.
    let nested = with(
        inherited_from_desktop(),
        &[("CLAUDE_PID", "4242"), ("CLAUDE_CODE_SESSION_ID", SESSION)],
    );
    let origin = place(&borrowed(&nested));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.inbox_socket, None);
    // The host session id is still forwarded: the backend decides whether the session is its
    // host session's own (PRD 03 FR-13b).
    assert_eq!(origin.host_session_id.as_deref(), Some(HOST));
    assert_eq!(origin.parent_session, None);
}

#[test]
fn only_a_socket_named_after_the_agent_is_trusted() {
    for (path, trusted) in [
        ("/tmp/cc-socks/4242.sock", true),
        ("4242.sock", true),
        ("/tmp/cc-socks/1717.sock", false),
        ("/tmp/cc-socks/42420.sock", false),
        ("/tmp/cc-socks/+4242.sock", false),
        ("/tmp/cc-socks/ 4242.sock", false),
        ("/tmp/cc-socks/4242", false),
        ("/tmp/cc-socks/4242.sock/", false),
        ("/tmp/cc-socks/inbox.sock", false),
        ("/tmp/4242.sock/inbox.sock", false),
    ] {
        let vars = with(desktop(), &[("CLAUDE_CODE_MESSAGING_SOCKET", path)]);
        assert_eq!(
            place(&borrowed(&vars)).inbox_socket.is_some(),
            trusted,
            "{path}"
        );
    }
}

#[test]
fn a_scrubbed_environment_still_reports_claude_code() {
    // A scrub left the entry point and removed the rest: Claude Code, with nothing else.
    let vars = [
        ("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1"),
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
    ];
    assert_eq!(
        place(&vars),
        Origin {
            tool: ReportingTool::ClaudeCode,
            pid: AGENT,
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
        }
    );

    // `CLAUDE_PID` and the session id are gone but the rest survived: still forwarded.
    let vars = with(
        desktop(),
        &[("CLAUDE_PID", ""), ("CLAUDE_CODE_SESSION_ID", "")],
    );
    let origin = place(&borrowed(&vars));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.host_session_id.as_deref(), Some(HOST));
    assert!(origin.inbox_socket.is_some());

    // Nothing left at all: the agent's executable still says Claude Code, native install included.
    let (origin, _) = place_process(
        &[("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1")],
        &process(
            Some("2.1.332"),
            Some("/home/user/.local/share/claude/versions/2.1.332"),
        ),
    );
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
}

#[test]
fn a_claude_pid_that_is_not_a_plain_pid_is_not_the_agent() {
    let node = process(Some("node"), Some("/opt/homebrew/bin/node"));
    for claude_pid in ["abc", " 4242", "4242 ", "+4242", "-4242", "0", "4242.0"] {
        let vars = with(
            desktop(),
            &[("CLAUDE_PID", claude_pid), ("CLAUDE_CODE_SESSION_ID", "")],
        );
        let (origin, asked) = place_process(&borrowed(&vars), &node);
        assert!(asked, "{claude_pid:?}");
        assert_eq!(origin.tool, unknown("node"), "{claude_pid:?}");
        assert_eq!(origin.inbox_socket, None, "{claude_pid:?}");
    }
}

#[test]
fn the_host_title_is_cut() {
    let title = "a".repeat(nakama_schema::limits::HOST_TITLE_CHARS + 10);
    let vars = with(desktop(), &[("CLAUDE_CODE_SESSION_NAME", &title)]);
    let origin = place(&borrowed(&vars));
    assert_eq!(
        origin.host_title.map(|title| title.chars().count()),
        Some(nakama_schema::limits::HOST_TITLE_CHARS)
    );
    let blank = with(desktop(), &[("CLAUDE_CODE_HOST_SESSION_ID", "  ")]);
    assert_eq!(place(&borrowed(&blank)).host_session_id, None);
}
