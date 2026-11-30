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
use std::io::{self, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use nakama_schema::Batch;
use nakama_schema::framing::encode_batch;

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

/// Connects within `budget`, retrying while the backlog is full. The standard library has no
/// Unix-socket connect timeout, so the connect runs on its own thread.
fn connect(path: PathBuf, budget: Duration) -> io::Result<UnixStream> {
    let deadline = Instant::now() + budget;
    run_with_timeout(budget, move || {
        connect_retrying(&path, deadline, |path| UnixStream::connect(path))
    })
    .ok_or(io::ErrorKind::TimedOut)?
}

/// Calls `connect` until it succeeds, retrying with a growing pause while it is refused for a full
/// backlog ([`is_backlog_full`]) and `path` is still a socket. Gives up with the last error when
/// the next pause would end past `deadline`.
///
/// Every other error returns at once: a missing socket (the app is not running), a path that is
/// not a socket, a permission error.
fn connect_retrying<S>(
    path: &Path,
    deadline: Instant,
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
        if Instant::now() + jittered >= deadline {
            return Err(error);
        }
        thread::sleep(jittered);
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
    use std::io::ErrorKind;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The sync hooks' connect budget, which these tests must fit in.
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
    /// the connect itself, not by another thread after a delay, so a loaded machine cannot make
    /// the tests miss the budget.
    const LISTENING_FROM: usize = 3;

    /// A socket file nobody listens on: connecting to it is refused, as with a full backlog.
    fn refusing_socket(dir: &TempDir) -> PathBuf {
        let socket = dir.socket();
        drop(UnixListener::bind(&socket).unwrap());
        socket
    }

    /// `connect_retrying` with a fake connect that fails with `errors` in turn, then succeeds.
    /// Returns the result and how many attempts it made.
    fn with_errors(path: &Path, errors: &[ErrorKind]) -> (io::Result<()>, usize) {
        let mut attempts = 0;
        let result = connect_retrying(path, Instant::now() + BUDGET, |_| {
            attempts += 1;
            errors
                .get(attempts - 1)
                .map_or(Ok(()), |&kind| Err(io::Error::from(kind)))
        });
        (result, attempts)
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
        let (result, attempts) = with_errors(&socket, &errors);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(attempts, errors.len() + 1);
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
            let (result, attempts) = with_errors(&socket, &[kind; 3]);
            assert_eq!(result.unwrap_err().kind(), kind);
            assert_eq!(attempts, 1, "{kind:?}");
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
            let (result, attempts) = with_errors(&path, &[ErrorKind::ConnectionRefused; 3]);
            assert_eq!(result.unwrap_err().kind(), ErrorKind::ConnectionRefused);
            assert_eq!(attempts, 1, "{}", path.display());
        }
    }

    #[test]
    fn a_missing_socket_fails_within_a_few_milliseconds() {
        let dir = TempDir::new();
        let mut attempts = 0;
        let started = Instant::now();
        let result = connect_retrying(&dir.socket(), Instant::now() + BUDGET, |path| {
            attempts += 1;
            UnixStream::connect(path)
        });
        let elapsed = started.elapsed();
        assert_eq!(result.unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(attempts, 1);
        assert!(elapsed < Duration::from_millis(20), "took {elapsed:?}");
    }

    /// An app that never accepts: the retries stop at the deadline. The last pause may overshoot
    /// it by a scheduling delay; in the helper, the connect thread's timeout is the hard bound.
    #[test]
    fn retries_give_up_by_the_deadline() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        let mut attempts = 0;
        let started = Instant::now();
        let result = connect_retrying(&socket, started + BUDGET, |path| {
            attempts += 1;
            UnixStream::connect(path)
        });
        let elapsed = started.elapsed();
        assert_eq!(result.unwrap_err().kind(), ErrorKind::ConnectionRefused);
        assert!(attempts > 3, "{attempts} attempts");
        assert!(
            elapsed + MAX_RETRY_PAUSE >= BUDGET,
            "gave up early: {elapsed:?}"
        );
        assert!(elapsed < BUDGET + BUDGET / 2, "took {elapsed:?}");
    }

    /// A socket that refuses the first connects, then gets a listener (the app finishing its
    /// start, or catching up): the event still gets through within the budget.
    #[test]
    fn a_listener_that_refuses_the_first_connects_is_reached() {
        let dir = TempDir::new();
        let socket = refusing_socket(&dir);
        let live = dir.0.join("live.sock");
        let listener = UnixListener::bind(&live).unwrap();
        let started = Instant::now();
        let mut attempts = 0;
        let result = connect_retrying(&socket, started + BUDGET, |path| {
            attempts += 1;
            if attempts == LISTENING_FROM {
                // Atomically: the path never goes missing, so the helper never sees `NotFound`.
                std::fs::rename(&live, path).unwrap();
            }
            UnixStream::connect(path)
        });
        assert!(result.is_ok(), "{result:?} after {:?}", started.elapsed());
        assert_eq!(attempts, LISTENING_FROM);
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

        let started = Instant::now();
        let mut attempts = 0;
        let mut accepted = None;
        let result = connect_retrying(&socket, started + BUDGET, |path| {
            attempts += 1;
            if attempts == LISTENING_FROM {
                // The app accepts one queued connection, freeing one place.
                accepted = Some(listener.accept().unwrap());
            }
            UnixStream::connect(path)
        });
        assert!(result.is_ok(), "{result:?} after {:?}", started.elapsed());
        assert_eq!(attempts, LISTENING_FROM);
        println!("{} queued; in after {attempts} attempts", queued.len());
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
