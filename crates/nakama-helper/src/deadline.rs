//! The helper's time budgets per hook (PRD 04 FR-3, spec question Q33), and the debug-only
//! override tests use to stretch them.
//!
//! The budgets follow whether Claude Code waits for the hook, by the rule the installer uses to
//! write the hook `async` or not ([`nakama_schema::hooks::runs_async`]):
//!
//! | Budget   | Waited for ([`WAITED`]) | Async ([`ASYNC`]) |
//! | -------- | ----------------------- | ----------------- |
//! | stdin    | 150 ms                  | 5 s               |
//! | connect  | 100 ms                  | 500 ms            |
//! | write    | 100 ms                  | 500 ms            |
//! | watchdog | 400 ms                  | 7.5 s             |
//!
//! A hook Claude Code waits for holds up the session for as long as the helper runs, so it keeps
//! the short budgets. Claude Code does not wait for an async hook, so its stdin budget is long
//! enough that a multi-MiB payload moving through the pipe is never lost, and still bounded, so a
//! caller that never closes stdin never leaves a helper behind. Unknown hook names get the short
//! budgets.
//!
//! Async hooks also get 500 ms to connect and to write, so a burst of hook runs past the socket's
//! accept backlog still delivers every event: a refused connect is retried for the whole connect
//! budget ([`crate::transport`]), and with 100 ms a burst of 256 lost events on a CI runner. The
//! risk, accepted in spec question Q33: the async rule is inferred from the hook's name, so if a
//! Claude Code version runs an async-installed hook synchronously (or a hand-edited entry drops
//! `async`), that hook can take up to 800 ms longer (400 ms more each to connect and to write)
//! when Nakama is down, stale or saturated.
//!
//! The watchdog is the sum of the steps and a margin, so it ends only a run that a step's timeout
//! failed to end: 50 ms for the waited-for hooks, whose payloads are small, and 1.5 s for the async
//! hooks, to parse a multi-MiB payload that arrived late in the stdin budget.
//!
//! A `PermissionRequest` held for the app's decision (RPL-1) keeps these budgets up to the hold,
//! which then moves the watchdog out by its own length ([`crate::watchdog::extend`]).

use std::time::Duration;

/// Environment variable that replaces every time budget (stdin, connect, write and the watchdog)
/// with its value in milliseconds, in debug builds only.
///
/// Tests that check an event arrives set it to a generous value: `cargo test` runs the debug
/// build, several times slower than release, and on a loaded machine it can miss the real
/// budgets and drop the event the test waits for. Tests that check the helper gives up in time
/// leave it unset. Release builds ignore it, so the budgets real sessions get (PRD 04 FR-3) can
/// never be stretched.
#[cfg(debug_assertions)]
pub const DEADLINE_ENV: &str = "NAKAMA_HOOK_DEADLINE_MS";

/// One run's time budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    /// Reading the payload from stdin until it closes. Parsing it comes after, bounded by the
    /// watchdog.
    pub stdin: Duration,
    /// Connecting to Nakama's socket, retries included.
    pub connect: Duration,
    /// Writing the batch, from the first byte to the last.
    pub write: Duration,
    /// The latest the process may still be running, from start to exit.
    pub watchdog: Duration,
}

/// For hooks Claude Code waits for (`Stop`, `StopFailure`, `SessionEnd`, `PermissionRequest`),
/// unknown hooks, and anything that is not a hook run.
pub const WAITED: Budgets = Budgets {
    stdin: Duration::from_millis(150),
    connect: Duration::from_millis(100),
    write: Duration::from_millis(100),
    watchdog: Duration::from_millis(400),
};

/// For hooks installed `async`.
pub const ASYNC: Budgets = Budgets {
    stdin: Duration::from_secs(5),
    connect: Duration::from_millis(500),
    write: Duration::from_millis(500),
    watchdog: Duration::from_millis(7_500),
};

impl Budgets {
    /// The budgets for a run of `hook` (`None`: not a hook run), stretched in debug builds by
    /// [`DEADLINE_ENV`].
    pub fn for_hook(hook: Option<&str>) -> Self {
        let budgets = if hook.is_some_and(nakama_schema::hooks::runs_async) {
            ASYNC
        } else {
            WAITED
        };
        Self {
            stdin: budget(budgets.stdin),
            connect: budget(budgets.connect),
            write: budget(budgets.write),
            watchdog: budget(budgets.watchdog),
        }
    }
}

/// `default`, or, in debug builds only, the value of [`DEADLINE_ENV`] if it is set.
fn budget(default: Duration) -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var(DEADLINE_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    default
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_outlasts_every_step() {
        for budgets in [WAITED, ASYNC] {
            let steps = budgets.stdin + budgets.connect + budgets.write;
            assert!(
                budgets.watchdog >= steps + Duration::from_millis(50),
                "{budgets:?}"
            );
        }
    }

    /// Q33: the hooks Claude Code waits for keep the budgets they had before HKH-8; async hooks
    /// get longer ones.
    #[test]
    fn waited_hooks_keep_the_short_budgets() {
        assert_eq!(WAITED.stdin, Duration::from_millis(150));
        assert_eq!(WAITED.connect, Duration::from_millis(100));
        assert_eq!(WAITED.write, Duration::from_millis(100));
        assert_eq!(WAITED.watchdog, Duration::from_millis(400));
        assert_eq!(ASYNC.stdin, Duration::from_secs(5));
        assert_eq!(ASYNC.connect, Duration::from_millis(500));
        assert_eq!(ASYNC.write, Duration::from_millis(500));
        assert_eq!(ASYNC.watchdog, Duration::from_millis(7_500));
    }

    /// The installer writes a hook `async` exactly when the helper gives it the long budgets.
    /// Checked against the entry Connect writes, not the shared rule alone, for every hook the
    /// installer knows, every hook the helper maps, and names neither knows.
    #[test]
    fn installer_and_helper_agree_on_every_hook() {
        use nakama_core::installer::targets::claude_hooks::{
            ADDITIONAL_EVENTS, EVENTS, HookForm, group,
        };

        let mapped = [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
            "StopFailure",
            "SessionEnd",
        ];
        let unknown = ["", "PreCompact", "PostToolBatch", "posttooluse"];
        let installed = || EVENTS.iter().chain(ADDITIONAL_EVENTS);
        for &hook in installed().chain(&mapped).chain(&unknown) {
            let installed_async = installed().any(|&event| event == hook) && {
                let entry = serde_json::to_value(group(
                    std::path::Path::new("/guard"),
                    hook,
                    HookForm::Exec,
                ))
                .unwrap();
                entry["hooks"][0]["async"] == serde_json::Value::Bool(true)
            };
            let budgets = Budgets::for_hook(Some(hook));
            assert_eq!(budgets == ASYNC, installed_async, "{hook:?}: {budgets:?}");
            assert_eq!(budgets == WAITED, !installed_async, "{hook:?}: {budgets:?}");
        }
        assert_eq!(Budgets::for_hook(None), WAITED);
    }
}
