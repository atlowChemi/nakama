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
//! watchdog ends the process once [`Budgets::watchdog`] has passed whatever is still running, and a
//! panic exits 0 instead of printing to stderr. The budgets depend on the hook ([`deadline`]).

mod deadline;
mod hook;
#[cfg(debug_assertions)]
mod probe;
mod timeout;
mod transport;

use std::process;
use std::thread;
use std::time::Duration;

use crate::deadline::Budgets;

fn main() {
    // Never print a panic message, and never exit with anything but 0. The release profile aborts
    // on panic, so exiting here, before the abort, is what keeps the exit code at 0.
    std::panic::set_hook(Box::new(|_| process::exit(0)));

    let mut args = std::env::args_os().skip(1);
    let hook_name = if args.next().is_some_and(|command| command == "hook") {
        args.next().and_then(|name| name.into_string().ok())
    } else {
        None
    };
    // The watchdog's limit depends on the hook, so it starts once the arguments are read.
    let budgets = Budgets::for_hook(hook_name.as_deref());
    start_watchdog(budgets.watchdog);

    if let Some(hook_name) = hook_name {
        // Debug builds only: a probe capture, when its folder exists (see `probe`).
        #[cfg(debug_assertions)]
        probe::start(&hook_name);
        hook::run(&hook_name);
        // Within this run's watchdog, which depends on the hook.
        #[cfg(debug_assertions)]
        probe::finish(budgets.watchdog);
    }
    process::exit(0);
}

/// Ends the process with exit code 0 once `limit` has passed. A backstop: the per-step timeouts
/// normally end the run well before it.
fn start_watchdog(limit: Duration) {
    // If the thread cannot start, the per-step timeouts still bound the run.
    let _ = thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || {
            thread::sleep(limit);
            process::exit(0);
        });
}
