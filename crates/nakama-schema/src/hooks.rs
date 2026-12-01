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
