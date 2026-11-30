//! The `nakama` helper binary: Claude Code hook, stdio MCP server, `push` and `statusline`.
//!
//! See `docs/prd/04-claude-code-hook-helper.md`. The helper runs inside other tools' sessions, so it
//! must never slow them down or break them: every path exits 0, silently, within a few hundred
//! milliseconds, whether or not Nakama is running (FR-3, FR-4).
//!
//! - `nakama hook <HookName>`: reads the hook payload from stdin and forwards one event to Nakama
//!   ([`hook`]).
//! - Anything else (no subcommand, an unknown one, a missing hook name) exits 0 at once, so a
//!   misconfigured hook can never break a session.
//!
//! Three layers keep the run bounded: each step has its own timeout ([`hook`], [`transport`]), a
//! watchdog ends the process at [`HARD_DEADLINE`] whatever is still running, and a panic exits 0
//! instead of printing to stderr.

mod deadline;
mod hook;
#[cfg(debug_assertions)]
mod probe;
mod timeout;
mod transport;

use std::process;
use std::thread;
use std::time::Duration;

/// The latest the process may still be running, from start to exit. A backstop: the per-step
/// timeouts normally end the run well before it.
const HARD_DEADLINE: Duration = Duration::from_millis(400);

fn main() {
    // Never print a panic message, and never exit with anything but 0. The release profile aborts
    // on panic, so exiting here, before the abort, is what keeps the exit code at 0.
    std::panic::set_hook(Box::new(|_| process::exit(0)));
    start_watchdog();

    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|command| command == "hook")
        && let Some(hook_name) = args.next().and_then(|name| name.into_string().ok())
    {
        // Debug builds only: a probe capture, when its folder exists (see `probe`).
        #[cfg(debug_assertions)]
        probe::start(&hook_name);
        hook::run(&hook_name);
        #[cfg(debug_assertions)]
        probe::finish(deadline::budget(HARD_DEADLINE));
    }
    process::exit(0);
}

/// Ends the process with exit code 0 once [`HARD_DEADLINE`] has passed (stretched in debug builds
/// by [`deadline::DEADLINE_ENV`]).
fn start_watchdog() {
    // If the thread cannot start, the per-step timeouts still bound the run.
    let _ = thread::Builder::new().name("watchdog".into()).spawn(|| {
        thread::sleep(deadline::budget(HARD_DEADLINE));
        process::exit(0);
    });
}
