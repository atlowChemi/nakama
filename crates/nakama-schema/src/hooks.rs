//! Claude Code's hook events, and whether Claude Code waits for each (spec questions Q33 and Q34).
//!
//! Two producers depend on it: the installer writes each hook's entry `async` or not, and the hook
//! helper picks its time budgets from the hook it runs for (PRD 04 FR-3). Both read
//! [`runs_async`], so they never disagree.
//!
//! A hook is in exactly one of [`ASYNC_HOOKS`] and [`WAITED_HOOKS`]. A hook in neither is treated
//! as waited for: the helper keeps its short budgets, which is safe for any hook. The installer's
//! tests check that every hook it installs is listed here, so none is installed sync by omission.

/// Hooks installed `async`: Claude Code starts them and does not wait for them to finish. The
/// helper never returns a decision for any of them; `Elicitation` and the sub-agent hooks join
/// where the installed Claude Code has them (INS-8).
pub const ASYNC_HOOKS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Elicitation",
    "ElicitationResult",
    "SubagentStart",
    "SubagentStop",
];

/// Hooks Claude Code waits for: `PermissionRequest`, whose answer it reads, and the hooks that fire
/// as a session ends, which an async hook would lose when the process exits (Q34).
pub const WAITED_HOOKS: &[&str] = &["PermissionRequest", "Stop", "StopFailure", "SessionEnd"];

/// The `timeout` the installer writes on its `PermissionRequest` entry, in seconds: one day. It is
/// also how long the helper holds a permission request for the app's decision (RPL-1, spec
/// question Q82), so the helper and Claude Code end a hold nobody answered at the same moment.
///
/// The hold is meant to last until the user answers, in Nakama or in the session's own prompt,
/// which Claude Code shows for the whole hold and which ends it at once (RPL-P1). Claude Code's
/// own default (600 s) would cut a hold nobody answered after ten minutes, so the entry sets a
/// long one. Claude Code times a hook with a JavaScript timer, which fires at once past
/// 2^31 - 1 ms (about 24.8 days), so the value stays well below that.
pub const PERMISSION_REQUEST_TIMEOUT_SECS: u32 = 24 * 60 * 60;

/// The `timeout`, in seconds, the installer writes on `hook`'s entry: [`PERMISSION_REQUEST_TIMEOUT_SECS`]
/// for `PermissionRequest`, none (Claude Code's default) for every other hook.
#[must_use]
pub fn timeout_secs(hook: &str) -> Option<u32> {
    (hook == "PermissionRequest").then_some(PERMISSION_REQUEST_TIMEOUT_SECS)
}

/// Whether Claude Code runs `hook` without waiting for it: it is in [`ASYNC_HOOKS`]. Unknown hook
/// names are not.
#[must_use]
pub fn runs_async(hook: &str) -> bool {
    ASYNC_HOOKS.contains(&hook)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_is_in_one_list_only() {
        for hook in ASYNC_HOOKS {
            assert!(!WAITED_HOOKS.contains(hook), "{hook}");
            assert!(runs_async(hook), "{hook}");
        }
        for hook in WAITED_HOOKS {
            assert!(!runs_async(hook), "{hook}");
        }
    }

    /// Only the hook that holds gets a timeout of its own, and Claude Code's timer can hold it.
    #[test]
    fn only_permission_request_has_a_timeout() {
        for hook in ASYNC_HOOKS.iter().chain(WAITED_HOOKS) {
            assert_eq!(
                timeout_secs(hook).is_some(),
                *hook == "PermissionRequest",
                "{hook}"
            );
        }
        let javascript_timer_max_ms = (1_u64 << 31) - 1;
        assert!(u64::from(PERMISSION_REQUEST_TIMEOUT_SECS) * 1000 < javascript_timer_max_ms);
    }

    #[test]
    fn unknown_hooks_are_waited_for() {
        for hook in [
            "",
            "PreCompact",
            "PostCompact",
            "PostToolBatch",
            "posttooluse",
            "PostToolUse ",
        ] {
            assert!(!runs_async(hook), "{hook:?}");
        }
    }
}
