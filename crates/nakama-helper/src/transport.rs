//! Sending framed batches to Nakama's socket, with hard timeouts.
//!
//! Nakama listens on a user-only Unix socket at `~/.nakama/nakama.sock` (spec question Q6). One
//! connection carries one framed batch (spec question Q2). Connecting and writing each have a hard
//! timeout ([`Budgets`]), so a missing, refusing, slow or stuck app costs the session at most a few
//! hundred milliseconds.
//!
//! A refused connect is retried while the socket file exists (HKH-7): macOS caps a socket's accept
//! backlog at 128 (`kern.ipc.somaxconn`), so in a burst of hook runs a live app can refuse a
//! connect until it has accepted the ones queued before it. A missing socket means the app is not
//! running, and fails at once.

use std::hash::{BuildHasher, RandomState};
use std::io::{self, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::framing::{encode_batch, read_response};
use nakama_schema::{Batch, Response};

use crate::deadline::Budgets;
use crate::timeout::run_with_timeout;

/// Environment variable that overrides the socket path, in debug builds only.
///
/// Tests (`cargo test` builds the debug binary) point the helper at a socket in a temporary
/// directory, so they never touch the user's `~/.nakama`. Release builds ignore it, so a variable
/// a developer exported can never send real sessions' events anywhere else.
#[cfg(debug_assertions)]
pub const SOCKET_PATH_ENV: &str = "NAKAMA_SOCKET";

/// The first pause before retrying a refused connect. Each later pause doubles, up to
/// [`MAX_RETRY_PAUSE`], and is jittered so a burst of helpers does not retry in lockstep.
const FIRST_RETRY_PAUSE: Duration = Duration::from_millis(1);

/// The longest pause between two connect attempts.
const MAX_RETRY_PAUSE: Duration = Duration::from_millis(16);

/// The socket to send to: `~/.nakama/nakama.sock` (spec question Q6), or, in debug builds only,
/// `NAKAMA_SOCKET` if set.
///
/// `None` when `HOME` is not set and there is no override.
pub fn socket_path() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os(SOCKET_PATH_ENV).filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".nakama").join("nakama.sock"))
}

/// Connects to `path` and writes `batch` as one framed line, within the connect and write
/// budgets.
///
/// # Errors
///
/// Fails if the batch cannot be serialized, or connecting or writing fails or times out
/// ([`io::ErrorKind::TimedOut`]). The helper never reports it; it only stops.
pub fn send_batch(path: PathBuf, batch: &Batch, budgets: &Budgets) -> io::Result<()> {
    let line = encode_batch(batch)?;
    let mut stream = connect(path, budgets.connect)?;
    write_all_by(&mut stream, &line, Instant::now() + budgets.write)
}

/// Sends `batch`, which carries a request, as [`send_batch`] does, then waits up to `wait` for the
/// app's one response line on the same connection (spec question Q2, SCH-4).
///
/// The connection stays open in both directions until the response arrives: the app reads a
/// closed writing side as the producer hanging up, and drops the request. Returning, for any
/// reason, closes it, which tells the app the producer stopped waiting.
///
/// `None` if the batch could not be sent (the app is not running, or is stuck), or no valid
/// response came within `wait` (the app closed the connection without one, or wrote something
/// else).
pub fn exchange(
    path: PathBuf,
    batch: &Batch,
    budgets: &Budgets,
    wait: Duration,
) -> Option<Response> {
    let line = encode_batch(batch).ok()?;
    let mut stream = connect(path, budgets.connect).ok()?;
    write_all_by(&mut stream, &line, Instant::now() + budgets.write).ok()?;
    stream
        .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
        .ok()?;
    read_response(&mut BufReader::new(&stream)).ok()
}

/// Connects within `budget`, retrying while the backlog is full. The standard library has no
/// Unix-socket connect timeout, so the connect runs on its own thread.
fn connect(path: PathBuf, budget: Duration) -> io::Result<UnixStream> {
    let deadline = Instant::now() + budget;
    run_with_timeout(budget, move || {
        connect_retrying(&path, deadline, &SystemClock, |path| {
            UnixStream::connect(path)
        })
    })
    .ok_or(io::ErrorKind::TimedOut)?
}

/// Where [`connect_retrying`] reads the time and pauses: the system clock in the helper, a
/// virtual one in tests, so they check the deadline exactly, whatever the machine's load.
trait Clock {
    fn now(&self) -> Instant;
    fn sleep(&self, duration: Duration);
}

struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }
}

/// Calls `connect` until it succeeds, retrying with a growing pause while it is refused for a full
/// backlog ([`is_backlog_full`]) and `path` is still a socket. Gives up with the last error when
/// the next pause would end at or past `deadline`, so no attempt starts after it.
///
/// Every other error returns at once: a missing socket (the app is not running), a path that is
/// not a socket, a permission error.
fn connect_retrying<S>(
    path: &Path,
    deadline: Instant,
    clock: &impl Clock,
    mut connect: impl FnMut(&Path) -> io::Result<S>,
) -> io::Result<S> {
    let mut pause = FIRST_RETRY_PAUSE;
    loop {
        let error = match connect(path) {
            Ok(stream) => return Ok(stream),
            Err(error) => error,
        };
        if !is_backlog_full(&error) || !is_socket(path) {
            return Err(error);
        }
        let jittered = jitter(pause);
        if clock.now() + jittered >= deadline {
            return Err(error);
        }
        clock.sleep(jittered);
        pause = (pause * 2).min(MAX_RETRY_PAUSE);
    }
}

/// Whether a failed connect may be a full accept backlog: refused (`ECONNREFUSED`, what macOS
/// returns) or would block (`EAGAIN`). A socket file nobody listens on is refused too; it is
/// retried until the deadline, like a full backlog, since the two look the same.
fn is_backlog_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::WouldBlock
    )
}

/// Whether `path` is a socket file.
fn is_socket(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket())
}

/// A random pause between half of `pause` and all of it.
fn jitter(pause: Duration) -> Duration {
    let half = pause / 2;
    let nanos = u64::try_from(half.as_nanos()).unwrap_or(u64::MAX).max(1);
    half + Duration::from_nanos(RandomState::new().hash_one(pause) % nanos)
}

/// Writes all of `bytes` before `deadline`, or fails with [`io::ErrorKind::TimedOut`].
///
/// Each write's timeout is the time left, so the whole batch, not each write, is bounded.
fn write_all_by(stream: &mut UnixStream, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        stream.set_write_timeout(Some(remaining))?;
        match stream.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::ErrorKind;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The sync hooks' connect budget, which these tests must fit in. Kept on a virtual clock
    /// ([`retrying`]), so a slow machine cannot make a test miss it.
    const BUDGET: Duration = crate::deadline::WAITED.connect;

    /// A temporary directory, removed on drop. Kept short: Unix socket paths are limited to 104
    /// bytes.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "nkt-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn socket(&self) -> PathBuf {
            self.0.join("nakama.sock")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The attempt from which the tests' sockets accept: the ones before it are refused. Freed by
    /// the connect itself, not by another thread after a delay.
    const LISTENING_FROM: usize = 3;

    /// A socket file nobody listens on: connecting to it is refused, as with a full backlog.
    fn refusing_socket(dir: &TempDir) -> PathBuf {
        let socket = dir.socket();
        drop(UnixListener::bind(&socket).unwrap());
        socket
    }

    /// A clock whose pauses take no time: each one moves it forward at once.
    struct VirtualClock(Cell<Instant>);

    impl Clock for VirtualClock {
        fn now(&self) -> Instant {
            self.0.get()
        }

        fn sleep(&self, duration: Duration) {
            self.0.set(self.0.get() + duration);
        }
    }

    /// More attempts than a [`BUDGET`] of pauses can hold (each is at least half a millisecond).
    const TOO_MANY_ATTEMPTS: usize = 1_000;

    /// What [`retrying`] saw.
    struct Retried<S> {
        result: io::Result<S>,
        attempts: usize,
        /// Virtual time from the start to the return.
        elapsed: Duration,
    }

    /// `connect_retrying` with a [`BUDGET`] deadline on a [`VirtualClock`]. Fails the test if an
    /// attempt starts at or past the deadline, or if the attempts never stop: a retry loop that
    /// ignores the deadline fails here, deterministically, instead of running long.
    fn retrying<S>(
        path: &Path,
        mut connect: impl FnMut(&Path, usize) -> io::Result<S>,
    ) -> Retried<S> {
        let started = Instant::now();
        let deadline = started + BUDGET;
        let clock = VirtualClock(Cell::new(started));
        let mut attempts = 0;
        let result = connect_retrying(path, deadline, &clock, |path| {
            attempts += 1;
            let now = clock.now();
            assert!(now < deadline, "attempt {attempts} at {:?}", now - started);
            assert!(attempts < TOO_MANY_ATTEMPTS, "the retries never stopped");
            connect(path, attempts)
        });
        Retried {
            result,
            attempts,
            elapsed: clock.now() - started,
        }
    }

    /// [`retrying`] with a fake connect that fails with `errors` in turn, then succeeds.
    fn with_errors(path: &Path, errors: &[ErrorKind]) -> Retried<()> {
        retrying(path, |_, attempt| {
            errors
                .get(attempt - 1)
                .map_or(Ok(()), |&kind| Err(io::Error::from(kind)))
        })
    }

    #[test]
    fn refused_and_would_block_are_retried_while_the_socket_exists() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        let errors = [
            ErrorKind::ConnectionRefused,
            ErrorKind::WouldBlock,
            ErrorKind::ConnectionRefused,
            ErrorKind::ConnectionRefused,
        ];
        let retried = with_errors(&socket, &errors);
        assert!(retried.result.is_ok(), "{:?}", retried.result);
        assert_eq!(retried.attempts, errors.len() + 1);
    }

    #[test]
    fn other_errors_fail_at_once() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::PermissionDenied,
            ErrorKind::InvalidInput,
            ErrorKind::ConnectionReset,
        ] {
            let retried = with_errors(&socket, &[kind; 3]);
            assert_eq!(retried.result.unwrap_err().kind(), kind);
            assert_eq!(retried.attempts, 1, "{kind:?}");
            assert_eq!(retried.elapsed, Duration::ZERO, "{kind:?}");
        }
    }

    /// A refused connect is not retried when there is no socket file: the app is not running, or
    /// the path is something else.
    #[test]
    fn refused_without_a_socket_file_fails_at_once() {
        let dir = TempDir::new();
        let regular_file = dir.0.join("file");
        std::fs::write(&regular_file, b"").unwrap();
        for path in [dir.socket(), regular_file, dir.0.clone()] {
            let retried = with_errors(&path, &[ErrorKind::ConnectionRefused; 3]);
            assert_eq!(
                retried.result.unwrap_err().kind(),
                ErrorKind::ConnectionRefused
            );
            assert_eq!(retried.attempts, 1, "{}", path.display());
            assert_eq!(retried.elapsed, Duration::ZERO, "{}", path.display());
        }
    }

    /// A missing socket costs one failed `connect` and no pause, so it returns within a few
    /// milliseconds (`tests/hook.rs` times the whole helper on that path).
    #[test]
    fn a_missing_socket_fails_at_once() {
        let dir = TempDir::new();
        let retried = retrying(&dir.socket(), |path, _| UnixStream::connect(path));
        assert_eq!(retried.result.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(retried.attempts, 1);
        assert_eq!(retried.elapsed, Duration::ZERO);
    }

    /// An app that never accepts: the retries go on until the next pause would reach the
    /// deadline, then stop, and no attempt starts after it ([`retrying`] checks each one).
    #[test]
    fn retries_give_up_by_the_deadline() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        let retried = retrying(&socket, |path, _| UnixStream::connect(path));
        assert_eq!(
            retried.result.unwrap_err().kind(),
            ErrorKind::ConnectionRefused
        );
        assert!(retried.attempts > 3, "{} attempts", retried.attempts);
        assert!(retried.elapsed < BUDGET, "took {:?}", retried.elapsed);
        assert!(
            retried.elapsed + MAX_RETRY_PAUSE >= BUDGET,
            "gave up early: {:?}",
            retried.elapsed
        );
    }

    /// A socket that refuses the first connects, then gets a listener (the app finishing its
    /// start, or catching up): the event still gets through within the budget.
    #[test]
    fn a_listener_that_refuses_the_first_connects_is_reached() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        let live = dir.0.join("live.sock");
        let listener = UnixListener::bind(&live).unwrap();
        let retried = retrying(&socket, |path, attempt| {
            if attempt == LISTENING_FROM {
                // Atomically: the path never goes missing, so the helper never sees `NotFound`.
                std::fs::rename(&live, path).unwrap();
            }
            UnixStream::connect(path)
        });
        assert!(retried.result.is_ok(), "{:?}", retried.result);
        assert_eq!(retried.attempts, LISTENING_FROM);
        listener.set_nonblocking(true).unwrap();
        listener.accept().unwrap();
    }

    /// A full accept backlog refuses connects until the app accepts one; then the retry gets in,
    /// within the budget.
    #[test]
    fn a_full_backlog_is_waited_out() {
        let dir = TempDir::new();
        let socket = dir.socket();
        let listener = UnixListener::bind(&socket).unwrap();
        let mut queued = Vec::new();
        let refused = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => queued.push(stream),
                Err(error) => break error,
            }
            assert!(queued.len() < 4096, "the backlog never filled");
        };
        assert_eq!(refused.kind(), ErrorKind::ConnectionRefused, "{refused}");

        let mut accepted = None;
        let retried = retrying(&socket, |path, attempt| {
            if attempt == LISTENING_FROM {
                // The app accepts one queued connection, freeing one place.
                accepted = Some(listener.accept().unwrap());
            }
            UnixStream::connect(path)
        });
        assert!(retried.result.is_ok(), "{:?}", retried.result);
        assert_eq!(retried.attempts, LISTENING_FROM);
        println!(
            "{} queued; in after {} attempts",
            queued.len(),
            retried.attempts
        );
    }

    #[test]
    fn jitter_stays_between_half_and_all_of_the_pause() {
        for pause in [FIRST_RETRY_PAUSE, MAX_RETRY_PAUSE, Duration::from_nanos(1)] {
            for _ in 0..100 {
                let jittered = jitter(pause);
                assert!(jittered >= pause / 2 && jittered <= pause, "{jittered:?}");
            }
        }
    }
}
