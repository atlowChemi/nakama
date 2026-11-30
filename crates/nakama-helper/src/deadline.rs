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
//! | watchdog | 400 ms                  | 6.5 s             |
//!
//! A hook Claude Code waits for holds up the session for as long as the helper runs, so it keeps
//! the short budgets. Claude Code does not wait for an async hook, so its budgets are long enough
//! that a multi-MiB payload or a briefly busy app never loses the event, and still bounded, so a
//! stuck caller or app never leaves a helper behind. Unknown hook names get the short budgets.
//!
//! The watchdog is the sum of the steps and a margin for parsing and starting up, so it ends only
//! a run that a step's timeout failed to end.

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
    watchdog: Duration::from_millis(6_500),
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

    /// Q33: the hooks Claude Code waits for keep the budgets they had before HKH-8.
    #[test]
    fn waited_hooks_keep_the_short_budgets() {
        assert_eq!(WAITED.stdin, Duration::from_millis(150));
        assert_eq!(WAITED.connect, Duration::from_millis(100));
        assert_eq!(WAITED.write, Duration::from_millis(100));
        assert_eq!(WAITED.watchdog, Duration::from_millis(400));
        assert_eq!(ASYNC.stdin, Duration::from_secs(5));
    }

    /// The installer writes a hook `async` exactly when the helper gives it the long budgets.
    /// Checked against the entry Connect writes, not the shared rule alone, for every hook the
    /// installer knows, every hook the helper maps, and names neither knows.
    #[test]
    fn installer_and_helper_agree_on_every_hook() {
        use nakama_core::installer::targets::claude_hooks::{EVENTS, HookForm, group};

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
        let unknown = ["", "PreCompact", "SubagentStop", "posttooluse"];
        for &hook in EVENTS.iter().chain(&mapped).chain(&unknown) {
            let installed_async = EVENTS.contains(&hook) && {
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
