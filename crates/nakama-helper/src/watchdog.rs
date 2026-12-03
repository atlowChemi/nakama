//! The backstop that ends the process once its time is up, whatever is still running.
//!
//! Every run starts it with [`Budgets::watchdog`](crate::deadline::Budgets::watchdog). A
//! permission request held for the app's decision (RPL-1) outlasts that by design, so the hold
//! moves the deadline out first ([`extend`]); the backstop still ends a hold whose own read
//! timeout failed to.

use std::process;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

/// When the process must have exited. `None` until [`start`].
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);

/// When [`start`] ran.
static STARTED: Mutex<Option<Instant>> = Mutex::new(None);

/// Starts the watchdog: the process exits with code 0, printing nothing, once `limit` has passed,
/// or the later deadline [`extend`] set.
pub fn start(limit: Duration) {
    let now = Instant::now();
    *STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(now);
    set(now + limit);
    // If the thread cannot start, the per-step timeouts still bound the run.
    let _ = thread::Builder::new().name("watchdog".into()).spawn(|| {
        loop {
            let now = Instant::now();
            match deadline() {
                Some(deadline) if deadline > now => thread::sleep(deadline - now),
                _ => process::exit(0),
            }
        }
    });
}

/// Moves the deadline to `limit` from now, if that is later than the current one.
pub fn extend(limit: Duration) {
    let until = Instant::now() + limit;
    if deadline().is_none_or(|deadline| deadline < until) {
        set(until);
    }
}

/// The run's whole limit, from [`start`] to the current deadline: the watchdog budget, or more
/// once a hold [`extend`]ed it. Zero before [`start`].
#[cfg(debug_assertions)]
pub fn limit() -> Duration {
    let started = *STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    started
        .zip(deadline())
        .map_or(Duration::ZERO, |(started, deadline)| deadline - started)
}

fn deadline() -> Option<Instant> {
    *DEADLINE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn set(deadline: Instant) {
    *DEADLINE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(deadline);
}
