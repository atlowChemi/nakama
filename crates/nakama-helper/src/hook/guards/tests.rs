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

/// Places a run whose process name must not be needed.
fn place(vars: &[(&str, &str)]) -> Origin {
    origin(env(vars), AGENT, Some(SESSION), |_| {
        panic!("the environment says what ran the hook; no process name is read")
    })
}

/// Places a run whose agent is named `name`, and says whether the name was read.
fn place_named(vars: &[(&str, &str)], name: Option<&str>) -> (Origin, bool) {
    let asked = Cell::new(false);
    let origin = origin(env(vars), AGENT, Some(SESSION), |pid| {
        assert_eq!(pid, AGENT);
        asked.set(true);
        name.map(str::to_owned)
    });
    (origin, asked.get())
}

fn other(name: &str) -> ReportingTool {
    ReportingTool::OtherAgent {
        name: name.to_owned(),
    }
}

fn session(id: &str) -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: id.to_owned(),
    }
}

/// A Claude Desktop session's own hook run, as HKH-P1 recorded it.
fn desktop() -> Vec<(&'static str, String)> {
    vec![
        ("CLAUDE_PID", AGENT.to_string()),
        ("CLAUDE_CODE_ENTRYPOINT", "claude-desktop".into()),
        ("CLAUDE_CODE_HOST_SESSION_ID", HOST.into()),
        ("CLAUDE_CODE_SESSION_ID", SESSION.into()),
        ("CLAUDE_PROJECT_DIR", "/work/project".into()),
        (
            "CLAUDE_CODE_MESSAGING_SOCKET",
            format!("/tmp/cc-socks/{AGENT}.sock"),
        ),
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
        (
            "CLAUDE_CODE_MESSAGING_SOCKET",
            format!("/tmp/cc-socks/{OUTER}.sock"),
        ),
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

#[test]
fn a_desktop_session_is_claude_code_with_its_environment() {
    assert_eq!(
        place(&borrowed(&desktop())),
        Origin {
            tool: ReportingTool::ClaudeCode,
            project_dir: Some("/work/project".into()),
            host_session_id: Some(HOST.into()),
            host_title: None,
            parent_session: None,
            inbox_socket: Some(format!("/tmp/cc-socks/{AGENT}.sock")),
        }
    );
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
fn a_background_job_is_labelled_and_tied_to_its_dispatcher() {
    let job = with(
        desktop(),
        &[("CLAUDE_JOB_DIR", "/home/user/.claude/jobs/job-1")],
    );
    // Claude Code names the job's own session: no dispatcher to tie it to.
    let origin = place(&borrowed(&job));
    assert_eq!(origin.tool, ReportingTool::ClaudeCodeBackgroundJob);
    assert_eq!(origin.parent_session, None);

    // The job's environment still names the session that dispatched it.
    let dispatched = with(job, &[("CLAUDE_CODE_SESSION_ID", OUTER_SESSION)]);
    let origin = place(&borrowed(&dispatched));
    assert_eq!(origin.tool, ReportingTool::ClaudeCodeBackgroundJob);
    assert_eq!(origin.parent_session, Some(session(OUTER_SESSION)));

    // An empty job folder is no job, and a session is never its own parent.
    let empty = with(
        desktop(),
        &[
            ("CLAUDE_JOB_DIR", ""),
            ("CLAUDE_CODE_SESSION_ID", OUTER_SESSION),
        ],
    );
    let origin = place(&borrowed(&empty));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.parent_session, None);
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
fn an_importer_started_from_a_claude_code_session_is_still_itself() {
    let vars = with(
        inherited_from_desktop(),
        &[("DEVIN_PROJECT_DIR", "/work/devin")],
    );
    assert_eq!(
        place(&borrowed(&vars)),
        Origin {
            tool: other("Devin"),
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
    let (origin, asked) = place_named(&[], Some("acme-agent"));
    assert!(asked);
    assert_eq!(
        origin,
        Origin {
            tool: ReportingTool::Unknown {
                process_name: Some("acme-agent".into()),
            },
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
        }
    );

    // Its name cannot be read: still unknown, never Claude Code.
    let (origin, _) = place_named(&[], None);
    assert_eq!(origin.tool, ReportingTool::Unknown { process_name: None });

    // It sets Claude Code's project folder for the hooks it imports, and nothing says it was
    // inherited.
    let (origin, _) = place_named(&[("CLAUDE_PROJECT_DIR", "/work/acme")], Some("acme-agent"));
    assert_eq!(origin.project_dir.as_deref(), Some("/work/acme"));
}

#[test]
fn an_unknown_importer_started_from_a_claude_code_session_forwards_nothing_inherited() {
    let (origin, asked) = place_named(&borrowed(&inherited_from_desktop()), Some("acme-agent"));
    assert!(asked);
    assert_eq!(
        origin,
        Origin {
            tool: ReportingTool::Unknown {
                process_name: Some("acme-agent".into()),
            },
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: Some(session(OUTER_SESSION)),
            inbox_socket: None,
        }
    );
}

#[test]
fn claude_by_process_name_is_claude_code() {
    let (origin, asked) = place_named(&[], Some("claude"));
    assert!(asked);
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
}

#[test]
fn an_inherited_socket_path_is_dropped() {
    // A nested Claude Code session (a `claude -p` in a Desktop session's shell) sets its own
    // `CLAUDE_PID` but kept the outer session's inbox socket.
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
            project_dir: None,
            host_session_id: None,
            host_title: None,
            parent_session: None,
            inbox_socket: None,
        }
    );

    // `CLAUDE_PID` is gone but the rest survived: still forwarded, socket included.
    let vars = with(desktop(), &[("CLAUDE_PID", "")]);
    let origin = place(&borrowed(&vars));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
    assert_eq!(origin.host_session_id.as_deref(), Some(HOST));
    assert!(origin.inbox_socket.is_some());

    // Nothing left at all: the agent's name still says Claude Code.
    let (origin, _) = place_named(&[("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB", "1")], Some("claude"));
    assert_eq!(origin.tool, ReportingTool::ClaudeCode);
}

#[test]
fn a_claude_pid_that_is_not_a_plain_pid_is_not_the_agent() {
    for claude_pid in ["abc", " 4242", "4242 ", "+4242", "-4242", "0", "4242.0"] {
        let vars = with(desktop(), &[("CLAUDE_PID", claude_pid)]);
        let (origin, asked) = place_named(&borrowed(&vars), Some("node"));
        assert!(asked, "{claude_pid:?}");
        assert_eq!(
            origin.tool,
            ReportingTool::Unknown {
                process_name: Some("node".into())
            },
            "{claude_pid:?}"
        );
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
