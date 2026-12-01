//! One producer connection: capped lines in, validated batches to the store, rejects logged.

use std::sync::Arc;
use std::time::Duration;

use nakama_schema::framing::{FrameError, decode_batch};
use nakama_schema::limits::MAX_LINE_BYTES;
use nakama_schema::{Batch, Message, SessionEvent, ValidationError};
use tokio::io::BufReader;
use tokio::net::UnixStream;

use super::Counters;
use super::line::{Line, read_line};
use super::writer::{SubmitError, WriterHandle};

/// Lines up to this size are validated on the connection's task; longer ones on Tokio's blocking
/// pool, so a large batch does not hold up other connections.
const INLINE_DECODE_BYTES: usize = 64 * 1024;

/// A line buffer that grew past this size is freed after its line, so an idle connection does
/// not keep a large allocation.
const KEPT_BUFFER_BYTES: usize = 1024 * 1024;

/// How many schema violations a reject log names. Each is a JSON Pointer and a schema keyword.
const LOGGED_VIOLATIONS: usize = 5;

/// Who sent a line, for logs: never the line itself.
#[derive(Debug, Clone, Copy)]
struct Peer {
    /// The server's number for this connection, counting from 1.
    connection: u64,
    /// The producer's process id, when the kernel reports it.
    pid: Option<i32>,
}

/// Reads batches from `stream` until the producer closes it, and stores each valid one before
/// reading the next line.
///
/// The stream stays whole (not split into halves) so the request framing of SCH-4 can write its
/// one reply line back on it, through the reader's [`BufReader::get_mut`], once the batch is
/// committed.
///
/// A line that starts and then makes no progress for `progress` closes the connection
/// ([`Line::Stalled`]).
pub(super) async fn handle(
    stream: UnixStream,
    connection: u64,
    writer: WriterHandle,
    counters: Arc<Counters>,
    progress: Duration,
) {
    let peer = Peer {
        connection,
        pid: stream.peer_cred().ok().and_then(|cred| cred.pid()),
    };
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        let found = match read_line(&mut reader, &mut line, MAX_LINE_BYTES, progress).await {
            Ok(Some(found)) => found,
            Ok(None) => break,
            Err(error) => {
                tracing::debug!(
                    %error,
                    connection = peer.connection,
                    peer_pid = peer.pid,
                    "reading from a producer failed"
                );
                break;
            }
        };
        match found {
            Line::Stalled { size } => {
                Counters::bump(&counters.stalled);
                tracing::warn!(
                    reason = "stalled",
                    size,
                    timeout_s = progress.as_secs(),
                    connection = peer.connection,
                    peer_pid = peer.pid,
                    "closed a connection whose partial line stopped arriving: its events are lost"
                );
                break;
            }
            Line::TooLong { size } => {
                Counters::bump(&counters.rejected_too_long);
                tracing::error!(
                    reason = "too_long",
                    size,
                    limit = MAX_LINE_BYTES,
                    connection = peer.connection,
                    peer_pid = peer.pid,
                    "dropped a line over the size cap: its events are lost"
                );
            }
            Line::Complete if line.iter().all(u8::is_ascii_whitespace) => {}
            Line::Complete => {
                let size = line.len();
                let Some((buffer, decoded)) = decode(std::mem::take(&mut line)).await else {
                    break;
                };
                line = buffer;
                match decoded {
                    Ok(batch) => {
                        counters.activity.touch();
                        if store(&writer, batch).await.is_err() {
                            // The store thread logged why it stopped, once, when it stopped.
                            Counters::bump(&counters.batches_lost);
                            tracing::warn!(
                                size,
                                connection = peer.connection,
                                peer_pid = peer.pid,
                                "the store thread has stopped: dropped a batch and closed the \
                                 connection"
                            );
                            break;
                        }
                    }
                    Err(error) => {
                        Counters::bump(&counters.rejected_invalid);
                        log_invalid(&error, size, peer);
                    }
                }
            }
        }
        if line.capacity() > KEPT_BUFFER_BYTES {
            line = Vec::new();
        }
    }
}

/// Validates and deserializes one line, returning the buffer for reuse. `None` when the runtime
/// is shutting down.
async fn decode(line: Vec<u8>) -> Option<(Vec<u8>, Result<Batch, FrameError>)> {
    if line.len() <= INLINE_DECODE_BYTES {
        let decoded = decode_batch(&line);
        return Some((line, decoded));
    }
    match tokio::task::spawn_blocking(move || {
        let decoded = decode_batch(&line);
        (line, decoded)
    })
    .await
    {
        Ok(result) => Some(result),
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(_) => None,
    }
}

/// Sends a batch's events to the store thread and waits until they are committed. An empty batch
/// stores nothing.
async fn store(writer: &WriterHandle, batch: Batch) -> Result<(), SubmitError> {
    let events: Vec<SessionEvent> = batch
        .messages
        .into_iter()
        .map(|Message::SessionEvent(event)| event)
        .collect();
    if events.is_empty() {
        return Ok(());
    }
    match writer.submit(events).await {
        // The store thread logged the failure; the connection goes on.
        Ok(()) | Err(SubmitError::Store) => Ok(()),
        Err(SubmitError::Closed) => Err(SubmitError::Closed),
    }
}

/// Logs a line that failed validation, with its reason, size and peer.
///
/// Never the line, and never a message that may quote it: a schema error's text can include the
/// failing value (a prompt preview, say), and a serde error can name a string it read. Only
/// positions, JSON Pointers, schema keywords and numbers are logged.
fn log_invalid(error: &FrameError, size: usize, peer: Peer) {
    let connection = peer.connection;
    let peer_pid = peer.pid;
    let message = "rejected a line that is not a valid batch";
    match error {
        FrameError::Invalid(ValidationError::Json(error)) => tracing::warn!(
            reason = "not_json",
            size,
            connection,
            peer_pid,
            category = ?error.classify(),
            line = error.line(),
            column = error.column(),
            "{message}"
        ),
        FrameError::Invalid(ValidationError::UnsupportedVersion { path, version }) => {
            tracing::warn!(
                reason = "unsupported_version",
                size,
                connection,
                peer_pid,
                path = %path,
                version,
                supported = nakama_schema::SCHEMA_VERSION,
                "{message}"
            );
        }
        FrameError::Invalid(ValidationError::Schema(violations)) => {
            let at = violations
                .iter()
                .take(LOGGED_VIOLATIONS)
                .map(|violation| {
                    let path = if violation.path.is_empty() {
                        "/"
                    } else {
                        &violation.path
                    };
                    format!("{path} ({})", violation.rule)
                })
                .collect::<Vec<_>>()
                .join(", ");
            tracing::warn!(
                reason = "schema",
                size,
                connection,
                peer_pid,
                violations = violations.len(),
                at = %at,
                "{message}"
            );
        }
        FrameError::Invalid(ValidationError::Deserialize(error)) => tracing::warn!(
            reason = "deserialize",
            size,
            connection,
            peer_pid,
            category = ?error.classify(),
            line = error.line(),
            column = error.column(),
            "{message}"
        ),
        // `read_line` already caps lines, and `decode_batch` reads no stream.
        FrameError::LineTooLong { limit } => tracing::error!(
            reason = "too_long",
            size,
            limit,
            connection,
            peer_pid,
            "dropped a line over the size cap: its events are lost"
        ),
        FrameError::Io(error) => tracing::warn!(
            reason = "io",
            size,
            connection,
            peer_pid,
            %error,
            "{message}"
        ),
    }
}
