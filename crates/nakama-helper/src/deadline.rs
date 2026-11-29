//! The helper's time budgets, and the debug-only override tests use to stretch them.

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

/// `default`, or, in debug builds only, the value of [`DEADLINE_ENV`] if it is set.
pub fn budget(default: Duration) -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var(DEADLINE_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    default
}
