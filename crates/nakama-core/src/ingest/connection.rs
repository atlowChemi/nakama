//! One producer connection: capped lines in, validated batches to the store, rejects logged, and
//! one response line back for each request.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use nakama_schema::framing::{
    FrameError, RequestHeader, decode_batch, encode_response, request_header,
};
use nakama_schema::limits::MAX_LINE_BYTES;
use nakama_schema::{
    Batch, Message, RejectReason, Request, Response, ResponseBody, SessionEvent, ValidationError,
};
use tokio::io::{AsyncBufRead, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::Counters;
use super::line::{Line, read_line};
use super::respond::{self, Responder, Unanswered};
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

/// How long a connection waits for its producer, and for a request's answer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timeouts {
    /// How long a started line may go without new bytes, and how long writing a response may
    /// take ([`super::IngestConfig::line_progress_timeout`]).
    pub(super) progress: Duration,
    /// The longest a request waits for its answer, whatever its own timeout says
    /// ([`super::IngestConfig::max_request_wait`]).
    pub(super) max_request_wait: Duration,
}

/// Reads batches from `stream` until the producer closes it, and stores each valid one before
/// reading the next line.
///
/// A batch that carries a request is answered with exactly one response line once it is
/// committed ([`answer`]), written back on the same stream through the reader's
/// [`BufReader::get_mut`]. A line that fails validation but carries a request's id is answered
/// with a `rejected` response. Nothing is written for any other line.
///
/// A line that starts and then makes no progress for `timeouts.progress` closes the connection
/// ([`Line::Stalled`]). Writing a response must finish within it too.
pub(super) async fn handle(
    stream: UnixStream,
    connection: u64,
    writer: WriterHandle,
    counters: Arc<Counters>,
    responder: Arc<dyn Responder>,
    timeouts: Timeouts,
) {
    let progress = timeouts.progress;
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
                let keep_reading = match decoded {
                    Ok(batch) => {
                        counters.activity.touch();
                        on_batch(
                            &mut reader,
                            batch,
                            size,
                            &writer,
                            &counters,
                            &*responder,
                            peer,
                            timeouts,
                        )
                        .await
                    }
                    Err((error, header)) => {
                        Counters::bump(&counters.rejected_invalid);
                        log_invalid(&error, size, peer);
                        match header {
                            Some(header) => {
                                reject_invalid(
                                    &mut reader,
                                    header,
                                    &error,
                                    &counters,
                                    peer,
                                    progress,
                                )
                                .await
                            }
                            None => true,
                        }
                    }
                };
                if !keep_reading {
                    break;
                }
            }
        }
        if line.capacity() > KEPT_BUFFER_BYTES {
            line = Vec::new();
        }
    }
}

/// A decoded line: a batch, or why it was rejected with what can still be read of its request.
type Decoded = Result<Batch, (FrameError, Option<RequestHeader>)>;

/// Validates and deserializes one line, returning the buffer for reuse; for a rejected line, also
/// reads its request's header ([`request_header`]). Large lines are handled on Tokio's blocking
/// pool. `None` when the runtime is shutting down.
async fn decode(line: Vec<u8>) -> Option<(Vec<u8>, Decoded)> {
    fn decode_now(line: &[u8]) -> Decoded {
        decode_batch(line).map_err(|error| (error, request_header(line)))
    }
    if line.len() <= INLINE_DECODE_BYTES {
        let decoded = decode_now(&line);
        return Some((line, decoded));
    }
    match tokio::task::spawn_blocking(move || {
        let decoded = decode_now(&line);
        (line, decoded)
    })
    .await
    {
        Ok(result) => Some(result),
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        Err(_) => None,
    }
}

/// Stores a valid batch and, if it carries a request, answers it ([`answer`]). Returns whether to
/// keep reading from the connection.
#[expect(
    clippy::too_many_arguments,
    reason = "the connection's parts, passed down from `handle`"
)]
async fn on_batch(
    reader: &mut BufReader<UnixStream>,
    mut batch: Batch,
    size: usize,
    writer: &WriterHandle,
    counters: &Counters,
    responder: &dyn Responder,
    peer: Peer,
    timeouts: Timeouts,
) -> bool {
    let request = batch.request.take();
    // The responder gets the messages too; copied only for a request.
    let messages = request.as_ref().map(|_| batch.messages.clone());
    let stored = store(writer, batch).await;
    if stored == Err(SubmitError::Closed) {
        // The store thread logged why it stopped, once, when it stopped.
        Counters::bump(&counters.batches_lost);
        tracing::warn!(
            size,
            connection = peer.connection,
            peer_pid = peer.pid,
            "the store thread has stopped: dropped a batch and closed the connection"
        );
    }
    let Some((request, messages)) = request.zip(messages) else {
        return stored != Err(SubmitError::Closed);
    };
    if stored.is_ok() {
        return answer(
            reader, request, messages, responder, counters, peer, timeouts,
        )
        .await;
    }
    let body = respond::rejected(
        RejectReason::Unavailable,
        "the app could not store the request's batch",
    );
    let written = reply(
        reader.get_mut(),
        &Response::to(&request, body),
        counters,
        peer,
        timeouts.progress,
    )
    .await;
    written && stored != Err(SubmitError::Closed)
}

/// Answers an invalid line that carries a request with a `rejected` response, in the request's
/// own version when the app accepts it ([`RequestHeader::response_version`]). Returns whether to
/// keep reading from the connection.
async fn reject_invalid(
    reader: &mut BufReader<UnixStream>,
    header: RequestHeader,
    error: &FrameError,
    counters: &Counters,
    peer: Peer,
    progress: Duration,
) -> bool {
    let response = Response {
        schema_version: header.response_version(),
        id: header.id,
        body: respond::rejected(RejectReason::Invalid, &error.to_string()),
    };
    reply(reader.get_mut(), &response, counters, peer, progress).await
}

/// Sends a batch's events to the store thread and waits until they are committed. An empty batch
/// stores nothing.
///
/// [`SubmitError::Store`] means the store failed to commit the batch and logged why; the
/// connection goes on. [`SubmitError::Closed`] means the store thread has stopped.
async fn store(writer: &WriterHandle, batch: Batch) -> Result<(), SubmitError> {
    let events: Vec<SessionEvent> = batch
        .messages
        .into_iter()
        .map(|Message::SessionEvent(event)| event)
        .collect();
    if events.is_empty() {
        return Ok(());
    }
    writer.submit(events).await
}

/// How waiting for a [`Responder`] ended.
enum Waited {
    /// The responder answered.
    Answered(ResponseBody),
    /// The request's timeout passed first.
    TimedOut,
    /// The producer closed the connection first.
    HungUp,
    /// The producer sent more on the connection before the answer: a protocol error.
    Pipelined,
}

/// Answers `request` on the connection: asks `responder`, then writes its answer as one line.
///
/// While the responder works, the connection is watched. When the producer closes it, or the
/// request's [`timeout_ms`](Request::timeout_ms) passes (clamped to
/// `timeouts.max_request_wait`), the responder's future is dropped, the responder is told why
/// ([`Responder::unanswered`]), and nothing is written. Bytes
/// that arrive before the answer are a protocol error (a producer waits for its answer before it
/// sends more): the request is answered `rejected` and the connection closed, its later lines
/// unread. This keeps the hang-up watch on, since bytes left in the buffer would hide a close
/// behind them.
///
/// Returns whether to keep reading from the connection: `false` once the producer has hung up,
/// broke the protocol, or the response could not be written.
async fn answer(
    reader: &mut BufReader<UnixStream>,
    request: Request,
    messages: Vec<Message>,
    responder: &dyn Responder,
    counters: &Counters,
    peer: Peer,
    timeouts: Timeouts,
) -> bool {
    let wait = Duration::from_millis(u64::from(request.timeout_ms)).min(timeouts.max_request_wait);
    let kind = request.body.kind();
    let waited = {
        let responding = responder.respond(request.clone(), messages);
        wait_for(responding, tokio::time::sleep(wait), reader).await
    };
    let body = match waited {
        Waited::Answered(body) => body,
        Waited::TimedOut => {
            responder.unanswered(&request, Unanswered::TimedOut);
            Counters::bump(&counters.requests_dropped);
            tracing::debug!(
                kind,
                request_id = %request.id,
                timeout_ms = request.timeout_ms,
                waited_ms = wait.as_millis(),
                connection = peer.connection,
                peer_pid = peer.pid,
                "a request's timeout passed before its answer: dropped it unanswered"
            );
            return true;
        }
        Waited::HungUp => {
            responder.unanswered(&request, Unanswered::HungUp);
            Counters::bump(&counters.requests_dropped);
            tracing::debug!(
                kind,
                request_id = %request.id,
                connection = peer.connection,
                peer_pid = peer.pid,
                "a producer closed its connection before its request's answer: dropped it"
            );
            return false;
        }
        Waited::Pipelined => {
            responder.unanswered(&request, Unanswered::Pipelined);
            // Counted by `reply`: a response when the rejection is written, else a drop.
            tracing::warn!(
                reason = "pipelined",
                kind,
                request_id = %request.id,
                connection = peer.connection,
                peer_pid = peer.pid,
                "a producer sent more before its request's answer: rejected the request and \
                 closed the connection; what it sent after the request is lost"
            );
            let body = respond::rejected(
                RejectReason::Invalid,
                "the producer sent more on the connection before the request's answer",
            );
            reply(
                reader.get_mut(),
                &Response::to(&request, body),
                counters,
                peer,
                timeouts.progress,
            )
            .await;
            return false;
        }
    };
    let response = Response::to(&request, body);
    reply(
        reader.get_mut(),
        &response,
        counters,
        peer,
        timeouts.progress,
    )
    .await
}

/// Waits for `responding`, until `timeout` completes, or the producer closes `reader`'s stream or
/// sends more on it.
async fn wait_for<R>(
    responding: impl Future<Output = ResponseBody>,
    timeout: impl Future<Output = ()>,
    reader: &mut R,
) -> Waited
where
    R: AsyncBufRead + Unpin,
{
    let mut responding = pin!(responding);
    let mut timeout = pin!(timeout);
    poll_fn(|cx| {
        if let Poll::Ready(body) = responding.as_mut().poll(cx) {
            return Poll::Ready(Waited::Answered(body));
        }
        if timeout.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Waited::TimedOut);
        }
        match Pin::new(&mut *reader).poll_fill_buf(cx) {
            Poll::Ready(Ok([]) | Err(_)) => Poll::Ready(Waited::HungUp),
            Poll::Ready(Ok(_)) => Poll::Ready(Waited::Pipelined),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

/// Writes `response` as one line on `stream`, within `progress`. Returns whether it was written.
async fn reply(
    stream: &mut UnixStream,
    response: &Response,
    counters: &Counters,
    peer: Peer,
    progress: Duration,
) -> bool {
    let line = match encode_response(response) {
        Ok(line) => line,
        Err(error) => {
            Counters::bump(&counters.requests_dropped);
            tracing::error!(%error, connection = peer.connection, "encoding a response failed");
            return false;
        }
    };
    let error = match tokio::time::timeout(progress, stream.write_all(&line)).await {
        Ok(Ok(())) => {
            Counters::bump(&counters.responses);
            return true;
        }
        Ok(Err(error)) => error.to_string(),
        Err(_) => format!("timed out after {} s", progress.as_secs()),
    };
    Counters::bump(&counters.requests_dropped);
    tracing::debug!(
        error,
        request_id = %response.id,
        connection = peer.connection,
        peer_pid = peer.pid,
        "writing a response failed: the producer stopped reading"
    );
    false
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
