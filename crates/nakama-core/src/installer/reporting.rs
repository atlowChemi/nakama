//! Whether a connected Claude Code is reporting (spec question Q40, INS-9).
//!
//! An invalid value elsewhere in `settings.json` can make Claude Code stop every hook, Nakama's
//! included, while Nakama's entries are present and correct: verify then calls the integration
//! healthy, yet no session reports. No file check can see it, so this looks at what happens
//! instead.
//!
//! Every Claude Code session fires `SessionStart` as its process starts, whether in a terminal or
//! in Claude Desktop (probe ING-P1), so a working integration delivers a batch within seconds of
//! each new agent. An agent that has run for [`QUIET_AFTER`] with no batch at all arriving since
//! it started is not reporting. Only agents that can be judged count:
//!
//! - **Started since the hooks were last written** ([`ReportingInput::since`]: the app's start or
//!   the last Connect or repair, whichever is later). An agent older than that ran its
//!   `SessionStart` before Nakama listened, or before the hooks were there, so its silence means
//!   nothing. Right after launch or Connect nothing is judged, so nothing false-alarms then.
//! - **A session, as far as the process table tells**: Claude Desktop's agents, which run only for
//!   sessions, and a terminal's `claude` with a controlling terminal that the user started at a
//!   shell's prompt (its parent is a shell and it leads its own process group,
//!   [`ClaudeProcess::at_prompt`]). A `claude` another tool or a script started (`claude mcp
//!   serve` from an editor, `bash script.sh` running `claude --bare -p`) fires no `SessionStart`
//!   or skips hooks, so it is left out.
//!   What the process table cannot tell apart stays possible: a `claude` subcommand typed at a
//!   prompt that runs for minutes, `sh -c 'claude -p …'` (`sh` runs a lone command in its own
//!   place), or a session left at its trust prompt. So the status says the
//!   integration *may* not be reporting, and what to check, without naming a cause.
//!
//! Any batch counts, not only that agent's: hooks stop for every session at once when the file is
//! invalid, and a batch of an ignored session's events still arrives ([`Activity`]), so ignoring a
//! folder never looks like silence. With no Claude Code running there is nothing to judge, so a
//! user who is not using Claude Code is never told it is not reporting.
//!
//! [`Activity`]: crate::ingest::Activity

use std::time::Duration;

use nakama_schema::Timestamp;
use serde::Serialize;

use crate::installer::claude_versions::{ClaudeKind, ClaudeProcess};

/// How long an agent may run without any batch arriving before the integration counts as not
/// reporting. `SessionStart` arrives within seconds; this leaves room for a slow start.
pub const QUIET_AFTER: Duration = Duration::from_secs(120);

/// Whether sessions report (Q40).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Reporting {
    /// Nothing to judge: not connected, hooks blocked by a setting (reported on their own), no
    /// Claude Code running, or none started long enough ago since the hooks were written.
    NotChecked,
    /// A Claude Code agent started since the hooks were written, and batches arrived after it.
    Reporting,
    /// Claude Code agents have run for [`QUIET_AFTER`] or more, and nothing arrived since they
    /// started. Claude Code may be ignoring its settings or its hooks: its `/doctor` lists
    /// settings errors.
    NotReporting {
        /// When the longest-running of them started.
        since: Timestamp,
    },
}

/// What the check looks at.
#[derive(Debug, Clone, Copy)]
pub struct ReportingInput<'a> {
    pub now: Timestamp,
    /// Since when every new agent should report: the later of the app's start (the ingest server
    /// listening) and the last time Nakama wrote the hooks (a Connect or a repair).
    pub since: Timestamp,
    /// When the ingest server last received a valid batch; `None` if never.
    pub last_batch: Option<Timestamp>,
    /// The Claude Code processes running now.
    pub processes: &'a [ClaudeProcess],
}

/// Whether the agents running in `input` report (see the [module documentation](self)).
#[must_use]
pub fn check(input: &ReportingInput<'_>) -> Reporting {
    let quiet = micros(QUIET_AFTER);
    let judged = input.processes.iter().filter_map(|process| {
        let started = process.started?;
        let session =
            process.kind == ClaudeKind::Desktop || (process.terminal && process.at_prompt);
        (session && started >= input.since).then_some(started)
    });
    let mut silent: Vec<Timestamp> = Vec::new();
    let mut heard = false;
    for started in judged {
        if input.last_batch.is_some_and(|batch| batch >= started) {
            heard = true;
        } else if input.now.as_micros().saturating_sub(started.as_micros()) >= quiet {
            silent.push(started);
        }
    }
    match silent.iter().min() {
        Some(&since) => Reporting::NotReporting { since },
        None if heard => Reporting::Reporting,
        None => Reporting::NotChecked,
    }
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60 * 1_000_000;
    /// The app started (and the hooks were checked) at minute 100.
    const LAUNCH: u64 = 100 * MINUTE;

    fn at(minutes: u64) -> Timestamp {
        Timestamp::from_micros(minutes * MINUTE)
    }

    fn agent(kind: ClaudeKind, started_minute: u64, terminal: bool) -> ClaudeProcess {
        ClaudeProcess {
            pid: 1,
            kind,
            version: None,
            started: Some(at(started_minute)),
            terminal,
            at_prompt: terminal,
        }
    }

    fn terminal(started_minute: u64) -> ClaudeProcess {
        agent(ClaudeKind::Terminal, started_minute, true)
    }

    fn desktop(started_minute: u64) -> ClaudeProcess {
        agent(ClaudeKind::Desktop, started_minute, false)
    }

    fn check_at(now: u64, last_batch: Option<u64>, processes: &[ClaudeProcess]) -> Reporting {
        check(&ReportingInput {
            now: at(now),
            since: Timestamp::from_micros(LAUNCH),
            last_batch: last_batch.map(at),
            processes,
        })
    }

    #[test]
    fn a_silent_agent_past_the_threshold_is_not_reporting() {
        for agent in [terminal(101), desktop(101)] {
            assert_eq!(
                check_at(104, None, &[agent]),
                Reporting::NotReporting { since: at(101) },
                "{agent:?}"
            );
            // A batch from before it started does not count.
            assert_eq!(
                check_at(104, Some(100), &[agent]),
                Reporting::NotReporting { since: at(101) },
            );
        }
        assert_eq!(
            check_at(
                110,
                Some(102),
                &[terminal(101), desktop(103), terminal(104)]
            ),
            Reporting::NotReporting { since: at(103) },
        );
    }

    #[test]
    fn a_batch_after_the_agent_started_is_reporting() {
        assert_eq!(
            check_at(130, Some(101), &[terminal(101)]),
            Reporting::Reporting
        );
        assert_eq!(
            check_at(130, Some(129), &[desktop(101), terminal(120)]),
            Reporting::Reporting
        );
    }

    #[test]
    fn no_claude_code_running_is_not_checked() {
        assert_eq!(check_at(500, None, &[]), Reporting::NotChecked);
        assert_eq!(check_at(500, Some(101), &[]), Reporting::NotChecked);
    }

    /// Right after launch (or Connect) nothing is judged: agents started before it are ignored,
    /// and a new one gets [`QUIET_AFTER`] to report.
    #[test]
    fn never_a_false_alarm_right_after_launch() {
        // An agent that was running before the app started, silent ever since.
        assert_eq!(check_at(300, None, &[terminal(50)]), Reporting::NotChecked);
        // One that started a minute ago and has not reported yet.
        assert_eq!(check_at(101, None, &[terminal(100)]), Reporting::NotChecked);
        assert_eq!(
            check_at(101, None, &[terminal(50), desktop(100)]),
            Reporting::NotChecked
        );
        // At the threshold, it counts.
        assert_eq!(
            check_at(102, None, &[terminal(100)]),
            Reporting::NotReporting { since: at(100) }
        );
    }

    /// A `claude` an app started without a terminal (an MCP server), one in a terminal that a
    /// tool or script started rather than a shell, and one whose start time is unknown are not
    /// judged.
    #[test]
    fn processes_that_are_not_sessions_are_not_judged() {
        let server = agent(ClaudeKind::Terminal, 101, false);
        assert_eq!(check_at(200, None, &[server]), Reporting::NotChecked);
        let from_a_tool = ClaudeProcess {
            at_prompt: false,
            ..terminal(101)
        };
        assert_eq!(check_at(200, None, &[from_a_tool]), Reporting::NotChecked);
        let detached_at_prompt = ClaudeProcess {
            terminal: false,
            ..terminal(101)
        };
        assert_eq!(
            check_at(200, None, &[detached_at_prompt]),
            Reporting::NotChecked
        );
        let unknown = ClaudeProcess {
            started: None,
            ..terminal(101)
        };
        assert_eq!(check_at(200, None, &[unknown]), Reporting::NotChecked);
    }
}
