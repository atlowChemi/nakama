//! A kqueue that reports process exits (`EVFILT_PROC` with `NOTE_EXIT`), and a wake-up
//! (`EVFILT_USER`) to stop the thread that waits on it.
//!
//! Through rustix: its `kevent` is `unsafe` only because an event may name a file descriptor that
//! must outlive the queue. These events name processes and a user event, never a file descriptor,
//! so each call is sound; that is the one `unsafe` surface of liveness.
//!
//! One queue is shared by two threads: the store thread adds and removes processes, and the
//! liveness thread waits for exits. The kernel allows that; each call is one system call that never
//! blocks, except [`Kqueue::wait`].

use std::io;
use std::os::fd::OwnedFd;
use std::ptr;
use std::time::Duration;

use rustix::buffer::spare_capacity;
use rustix::event::kqueue::{self, Event, EventFilter, EventFlags, ProcessEvents, UserFlags};
use rustix::io::Errno;
use rustix::process::Pid;

/// The `EVFILT_USER` identifier of the wake-up.
const WAKE: isize = 0;

/// How many events one [`Kqueue::wait`] returns at most.
pub(super) const WAIT_EVENTS: usize = 64;

/// A kqueue watching processes for their exit.
#[derive(Debug)]
pub(super) struct Kqueue {
    fd: OwnedFd,
}

/// Why a process could not be watched.
#[derive(Debug)]
pub(super) enum WatchError {
    /// No process has the PID: it has already exited.
    Gone,
    /// The kernel refused for another reason, such as no memory left.
    Other(io::Error),
}

impl Kqueue {
    /// A new queue, with its wake-up registered.
    pub(super) fn new() -> io::Result<Self> {
        let queue = Self {
            fd: kqueue::kqueue()?,
        };
        let wake = Event::new(
            EventFilter::User {
                ident: WAKE,
                flags: UserFlags::empty(),
                user_flags: kqueue::UserDefinedFlags::new(0),
            },
            // Cleared once reported, so one wake-up is seen once.
            EventFlags::ADD | EventFlags::CLEAR,
            ptr::null_mut(),
        );
        queue.change(&wake)?;
        Ok(queue)
    }

    /// Reports the exit of process `pid` to [`Kqueue::wait`], once.
    pub(super) fn watch(&self, pid: u32) -> Result<(), WatchError> {
        let Some(pid) = to_pid(pid) else {
            return Err(WatchError::Gone);
        };
        let event = Event::new(
            EventFilter::Proc {
                pid,
                flags: ProcessEvents::EXIT,
            },
            EventFlags::ADD | EventFlags::ONESHOT,
            ptr::null_mut(),
        );
        self.change(&event).map_err(|error| {
            if error.raw_os_error() == Some(Errno::SRCH.raw_os_error()) {
                WatchError::Gone
            } else {
                WatchError::Other(error)
            }
        })
    }

    /// Stops watching process `pid`. Nothing happens when it is not watched or has exited.
    pub(super) fn forget(&self, pid: u32) {
        let Some(pid) = to_pid(pid) else {
            return;
        };
        let event = Event::new(
            EventFilter::Proc {
                pid,
                flags: ProcessEvents::EXIT,
            },
            EventFlags::DELETE,
            ptr::null_mut(),
        );
        // Fails only when the registration is already gone (the process exited, or was never
        // watched): nothing to undo.
        let _ = self.change(&event);
    }

    /// Ends the current or next [`Kqueue::wait`].
    pub(super) fn wake(&self) -> io::Result<()> {
        let trigger = Event::new(
            EventFilter::User {
                ident: WAKE,
                flags: UserFlags::TRIGGER,
                user_flags: kqueue::UserDefinedFlags::new(0),
            },
            EventFlags::empty(),
            ptr::null_mut(),
        );
        self.change(&trigger)
    }

    /// Waits until a watched process exits or [`Kqueue::wake`] is called, up to `timeout` (`None`:
    /// no limit), and returns the PIDs of up to [`WAIT_EVENTS`] processes that exited. An interrupted
    /// wait returns none.
    pub(super) fn wait(&self, timeout: Option<Duration>) -> io::Result<Vec<u32>> {
        let mut events = Vec::with_capacity(WAIT_EVENTS);
        // SAFETY: no event passed (none) or returned names a file descriptor: see the module docs.
        #[expect(
            unsafe_code,
            reason = "rustix's `kevent`, sound here: no event names a file descriptor"
        )]
        let waited = unsafe { kqueue::kevent(&self.fd, &[], spare_capacity(&mut events), timeout) };
        match waited {
            Ok(_) => {}
            Err(Errno::INTR) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        }
        // The wake-up only ends the wait; the caller checks why.
        Ok(events
            .iter()
            .filter_map(|event| match event.filter() {
                EventFilter::Proc { pid, flags } if flags.contains(ProcessEvents::EXIT) => {
                    Some(pid.as_raw_nonzero().get().unsigned_abs())
                }
                _ => None,
            })
            .collect())
    }

    /// Applies one change, failing with the kernel's error for it. Never blocks: no event is
    /// asked back, so an error comes back as the call's own.
    fn change(&self, event: &Event) -> io::Result<()> {
        let mut none: [Event; 0] = [];
        // SAFETY: `event` names a process or the user event, never a file descriptor: see the
        // module docs.
        #[expect(
            unsafe_code,
            reason = "rustix's `kevent`, sound here: no event names a file descriptor"
        )]
        let changed = unsafe {
            kqueue::kevent(
                &self.fd,
                std::slice::from_ref(event),
                &mut none,
                Some(Duration::ZERO),
            )
        };
        changed.map(|_| ()).map_err(io::Error::from)
    }
}

/// `pid` as the kernel's PID type: `None` for 0 and for what does not fit.
fn to_pid(pid: u32) -> Option<Pid> {
    Pid::from_raw(i32::try_from(pid).ok()?)
}
