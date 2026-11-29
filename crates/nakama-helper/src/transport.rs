//! Sending framed batches to Nakama's socket, with hard timeouts.
//!
//! Nakama listens on a user-only Unix socket at `~/.nakama/nakama.sock` (spec question Q6). One
//! connection carries one framed batch (spec question Q2). Connecting and writing each have a hard
//! timeout, so a missing, refusing, slow or stuck app costs the session at most a few hundred
//! milliseconds.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nakama_schema::Batch;
use nakama_schema::framing::encode_batch;

use crate::deadline::budget;
use crate::timeout::run_with_timeout;

/// Environment variable that overrides the socket path, in debug builds only.
///
/// Tests (`cargo test` builds the debug binary) point the helper at a socket in a temporary
/// directory, so they never touch the user's `~/.nakama`. Release builds ignore it, so a variable
/// a developer exported can never send real sessions' events anywhere else.
#[cfg(debug_assertions)]
pub const SOCKET_PATH_ENV: &str = "NAKAMA_SOCKET";

/// Longest the helper waits to connect to the socket.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(100);

/// Longest the helper spends writing one batch, from the first byte to the last.
const WRITE_TIMEOUT: Duration = Duration::from_millis(100);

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
/// timeouts.
///
/// # Errors
///
/// Fails if the batch cannot be serialized, or connecting or writing fails or times out
/// ([`io::ErrorKind::TimedOut`]). The helper never reports it; it only stops.
pub fn send_batch(path: PathBuf, batch: &Batch) -> io::Result<()> {
    let line = encode_batch(batch)?;
    let mut stream = connect(path)?;
    write_all_by(&mut stream, &line, Instant::now() + budget(WRITE_TIMEOUT))
}

/// Connects within [`CONNECT_TIMEOUT`]. The standard library has no Unix-socket connect timeout,
/// so the connect runs on its own thread.
fn connect(path: PathBuf) -> io::Result<UnixStream> {
    run_with_timeout(budget(CONNECT_TIMEOUT), move || UnixStream::connect(path))
        .ok_or(io::ErrorKind::TimedOut)?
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
