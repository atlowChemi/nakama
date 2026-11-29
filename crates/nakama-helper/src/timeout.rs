//! Running a blocking call with a deadline, without an async runtime.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Runs `work` on its own thread and returns its result if it finishes within `timeout`.
///
/// Returns `None` on timeout, or if the thread could not start. A timed-out call keeps running in
/// the background until the process exits, which the helper does right after.
pub fn run_with_timeout<T, F>(timeout: Duration, work: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            // The receiver is gone if the caller timed out; nothing to do then.
            let _ = sender.send(work());
        })
        .ok()?;
    receiver.recv_timeout(timeout).ok()
}
