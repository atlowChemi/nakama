//! Where there is no kqueue (Nakama runs on macOS): liveness cannot start, so nothing is watched
//! and sessions end only by their hooks or staleness.

use std::io;
use std::time::Duration;

/// How many events one [`Kqueue::wait`] returns at most.
pub(super) const WAIT_EVENTS: usize = 64;

/// No kqueue: [`Kqueue::new`] always fails.
#[derive(Debug)]
pub(super) struct Kqueue;

/// Why a process could not be watched.
#[derive(Debug)]
pub(super) enum WatchError {
    /// No process has the PID.
    Gone,
    /// Any other failure.
    Other(io::Error),
}

impl Kqueue {
    pub(super) fn new() -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn watch(&self, _pid: u32) -> Result<(), WatchError> {
        Err(WatchError::Other(io::ErrorKind::Unsupported.into()))
    }

    pub(super) fn forget(&self, _pid: u32) {}

    pub(super) fn wake(&self) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn wait(&self, _timeout: Option<Duration>) -> io::Result<Vec<u32>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
