//! Newline-delimited JSON framing (PRD 02 FR-9, spec question Q2).
//!
//! A producer writes one [`Batch`] per line: compact JSON followed by `\n`. Compact JSON never
//! contains a raw newline (newlines inside strings are escaped), so a line is always exactly one
//! batch. The reader skips blank lines and accepts a trailing `\r`. Each line is checked with
//! [`validate_batch`] against the generated JSON Schema before it is deserialized.
//!
//! The only size check is the line cap, [`MAX_LINE_BYTES`] (16 MiB), which protects memory: no
//! field is rejected for its length (spec question Q30). A line over the cap is rejected with
//! [`FrameError::LineTooLong`] without being buffered or parsed. It is never dropped silently:
//! the backend must log it loudly with the producer's source (ING-3), since it means a real event
//! was lost.
//!
//! # Requests and responses
//!
//! A batch that carries a [`Request`](crate::Request) asks the app for an answer (permission
//! decisions, PRD 09; MCP relays, PRD 12). The producer writes the batch as above and keeps the
//! connection open; the app stores the batch's messages, then writes exactly one [`Response`]
//! line back on the same connection, framed the same way ([`write_response`]). The producer reads
//! it with [`read_response`], under a read timeout of its own: past its
//! [`timeout_ms`](crate::Request::timeout_ms) it stops reading and closes the connection, and the
//! app, seeing the connection close or the timeout pass, drops the request and writes nothing.
//! The app cannot tell a closed connection from one whose writing side alone was shut down, so a
//! producer keeps both sides open until it has its response. The app waits at most
//! [`MAX_REQUEST_WAIT_MS`](crate::limits::MAX_REQUEST_WAIT_MS), whatever the request asks.
//!
//! A batch without a request gets nothing back, so a producer that writes and closes at once
//! (the hook helper for every other hook) works as before. An app from before requests stores a
//! request's batch like any other (unknown properties are allowed) and never answers; the
//! producer's timeout covers that case like a busy app.
//!
//! When a line that carries a request fails validation, the app still answers it, with a
//! [`Rejected`](crate::ResponseBody::Rejected) response, as long as it can read the request's id
//! ([`request_header`]). A line over the cap is not read at all, so it gets no answer.
//!
//! While a request waits for its answer, the producer sends nothing more on the connection: the
//! app watches it for the producer hanging up, and bytes that arrive before the answer are a
//! protocol error. The app then answers `rejected` (`invalid`) and closes the connection,
//! unread. After the response line, the producer may send further batches.

use std::fmt;
use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::Value;

use crate::batch::Batch;
use crate::limits::MAX_LINE_BYTES;
use crate::request::Response;
use crate::validate::{ValidationError, check_version, validate_batch};

/// Encodes `batch` as one framed line: compact JSON and a trailing `\n`.
///
/// # Errors
///
/// Returns an error if the batch cannot be serialized.
pub fn encode_batch(batch: &Batch) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = serde_json::to_vec(batch)?;
    line.push(b'\n');
    Ok(line)
}

/// Writes `batch` to `writer` as one framed line. Does not flush.
///
/// # Errors
///
/// Returns an error if the batch cannot be serialized or the write fails.
pub fn write_batch<W: Write>(writer: &mut W, batch: &Batch) -> io::Result<()> {
    writer.write_all(&encode_batch(batch)?)
}

/// Decodes one line (without its `\n`; a trailing `\r` is ignored) into a [`Batch`], validating
/// it against the generated JSON Schema first ([`validate_batch`]).
///
/// # Errors
///
/// Returns [`FrameError::LineTooLong`] if the line exceeds [`MAX_LINE_BYTES`], or
/// [`FrameError::Invalid`] if it is not a valid batch.
pub fn decode_batch(line: &[u8]) -> Result<Batch, FrameError> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() > MAX_LINE_BYTES {
        return Err(FrameError::LineTooLong {
            limit: MAX_LINE_BYTES,
        });
    }
    validate_batch(line).map_err(FrameError::Invalid)
}

/// What the app can still read of the request in a line that failed validation, so it can answer
/// it with a [`Rejected`](crate::ResponseBody::Rejected) response ([`request_header`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHeader {
    /// The request's id: the string at `/request/id`.
    pub id: String,
    /// The request's `schema_version`, when it is an integer.
    pub schema_version: Option<u64>,
}

impl RequestHeader {
    /// The version to answer in: the request's own when this app accepts it, else
    /// [`crate::SCHEMA_VERSION`] (the request's version may be why it was rejected).
    #[must_use]
    pub fn response_version(&self) -> u32 {
        self.schema_version
            .and_then(|version| u32::try_from(version).ok())
            .filter(|&version| crate::is_supported_schema_version(version))
            .unwrap_or(crate::SCHEMA_VERSION)
    }
}

/// The request in a line that failed validation, if the line is a JSON object whose `request`
/// has a string `id`. `None` for a line that is not JSON, or carries no request or no readable
/// id.
///
/// Only for lines [`decode_batch`] rejected; a valid batch's request is in
/// [`Batch::request`].
#[must_use]
pub fn request_header(line: &[u8]) -> Option<RequestHeader> {
    /// Only the request's id and version; everything else in the line is skipped.
    #[derive(Deserialize)]
    struct Line {
        request: Option<Header>,
    }
    #[derive(Deserialize)]
    struct Header {
        id: Option<Value>,
        schema_version: Option<Value>,
    }
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let header = serde_json::from_slice::<Line>(line).ok()?.request?;
    let Some(Value::String(id)) = header.id else {
        return None;
    };
    Some(RequestHeader {
        id,
        schema_version: header.schema_version.as_ref().and_then(Value::as_u64),
    })
}

/// Encodes `response` as one framed line: compact JSON and a trailing `\n`.
///
/// # Errors
///
/// Returns an error if the response cannot be serialized.
pub fn encode_response(response: &Response) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = serde_json::to_vec(response)?;
    line.push(b'\n');
    Ok(line)
}

/// Writes `response` to `writer` as one framed line. Does not flush.
///
/// # Errors
///
/// Returns an error if the response cannot be serialized or the write fails.
pub fn write_response<W: Write>(writer: &mut W, response: &Response) -> io::Result<()> {
    writer.write_all(&encode_response(response)?)
}

/// Decodes one response line (without its `\n`; a trailing `\r` is ignored).
///
/// The schema version is checked first, as for batches, so a response from a newer app reads as
/// [`ResponseError::UnsupportedVersion`] rather than as a malformed one. The rest is checked by
/// deserializing: unknown properties are allowed, unknown tags rejected, as in
/// [`crate::response_schema`].
///
/// # Errors
///
/// [`ResponseError::LineTooLong`] if the line exceeds [`MAX_LINE_BYTES`],
/// [`ResponseError::UnsupportedVersion`] for a schema version this producer does not accept, and
/// [`ResponseError::Invalid`] if it is not a response.
pub fn decode_response(line: &[u8]) -> Result<Response, ResponseError> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() > MAX_LINE_BYTES {
        return Err(ResponseError::LineTooLong {
            limit: MAX_LINE_BYTES,
        });
    }
    let value: Value = serde_json::from_slice(line).map_err(ResponseError::Invalid)?;
    if let Err(ValidationError::UnsupportedVersion { version, .. }) =
        check_version(&value, "/schema_version".to_owned())
    {
        return Err(ResponseError::UnsupportedVersion { version });
    }
    Response::deserialize(value).map_err(ResponseError::Invalid)
}

/// Reads the one response line the app writes for a request, skipping blank lines.
///
/// Waits as long as `reader` does: on a socket, set a read timeout first (the request's
/// [`timeout_ms`](crate::Request::timeout_ms)). When it passes, the error
/// [`is_timeout`](ResponseError::is_timeout); the producer should then close the connection, which
/// tells the app to drop the request.
///
/// # Errors
///
/// [`ResponseError::Closed`] if the stream ends before a response, [`ResponseError::Io`] if
/// reading fails or times out, and the errors of [`decode_response`].
pub fn read_response<R: BufRead>(reader: &mut R) -> Result<Response, ResponseError> {
    let mut line = Vec::new();
    loop {
        match read_capped_line(reader, &mut line, MAX_LINE_BYTES).map_err(ResponseError::Io)? {
            None => return Err(ResponseError::Closed),
            Some(Line::TooLong) => {
                return Err(ResponseError::LineTooLong {
                    limit: MAX_LINE_BYTES,
                });
            }
            Some(Line::Complete) if line.iter().all(u8::is_ascii_whitespace) => {}
            Some(Line::Complete) => return decode_response(&line),
        }
    }
}

/// Reads framed batches from a stream, one per line.
///
/// Iterating yields each batch in order and ends at end of stream. A line that is too long or not
/// a valid batch yields an error and is skipped, so later lines still read; an I/O error ends the
/// iteration after it is yielded.
#[derive(Debug)]
pub struct BatchReader<R> {
    reader: R,
    max_line_bytes: usize,
    line: Vec<u8>,
    failed: bool,
}

impl<R: BufRead> BatchReader<R> {
    /// A reader with the default line limit, [`MAX_LINE_BYTES`].
    pub fn new(reader: R) -> Self {
        Self::with_max_line_bytes(reader, MAX_LINE_BYTES)
    }

    /// A reader that rejects lines longer than `max_line_bytes` (newline excluded) without
    /// buffering them.
    pub fn with_max_line_bytes(reader: R, max_line_bytes: usize) -> Self {
        Self {
            reader,
            max_line_bytes,
            line: Vec::new(),
            failed: false,
        }
    }

    /// Reads the next batch, or `None` at end of stream.
    ///
    /// # Errors
    ///
    /// Returns [`FrameError::Io`] if reading fails, [`FrameError::LineTooLong`] if a line
    /// exceeds the limit (the rest of that line is discarded), or [`FrameError::Invalid`] if a
    /// line is not a valid batch.
    pub fn read_batch(&mut self) -> Result<Option<Batch>, FrameError> {
        loop {
            match self.read_line()? {
                None => return Ok(None),
                Some(Line::TooLong) => {
                    return Err(FrameError::LineTooLong {
                        limit: self.max_line_bytes,
                    });
                }
                Some(Line::Complete) => {
                    let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
                    if line.iter().all(u8::is_ascii_whitespace) {
                        continue;
                    }
                    return validate_batch(line).map(Some).map_err(FrameError::Invalid);
                }
            }
        }
    }

    /// Reads one line into `self.line`, without its `\n`.
    fn read_line(&mut self) -> io::Result<Option<Line>> {
        read_capped_line(&mut self.reader, &mut self.line, self.max_line_bytes)
    }
}

/// Reads the next line from `reader` into `line` (cleared first), without its `\n`, or `None` at
/// end of stream. A final line without `\n` still counts.
///
/// A line longer than `max` bytes (a trailing `\r` aside) is read to its end but not kept:
/// [`Line::TooLong`].
fn read_capped_line<R: BufRead>(
    reader: &mut R,
    line: &mut Vec<u8>,
    max: usize,
) -> io::Result<Option<Line>> {
    line.clear();
    let mut too_long = false;
    let mut read_any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            // End of stream; a final line without `\n` still counts.
            return Ok(match (read_any, too_long) {
                (false, _) => None,
                (true, true) => Some(Line::TooLong),
                (true, false) => Some(Line::Complete),
            });
        }
        read_any = true;
        let (chunk, consumed, done) = match available.iter().position(|&byte| byte == b'\n') {
            Some(newline) => (&available[..newline], newline + 1, true),
            None => (available, available.len(), false),
        };
        if !too_long {
            if line.len() + chunk.len() > max + 1 {
                // Keep reading to the end of the line, but stop buffering it. One spare byte
                // allows for a trailing `\r`.
                too_long = true;
                line.clear();
            } else {
                line.extend_from_slice(chunk);
            }
        }
        reader.consume(consumed);
        if done {
            break;
        }
    }
    let without_cr = line.strip_suffix(b"\r").unwrap_or(line).len();
    if too_long || without_cr > max {
        return Ok(Some(Line::TooLong));
    }
    Ok(Some(Line::Complete))
}

impl<R: BufRead> Iterator for BatchReader<R> {
    type Item = Result<Batch, FrameError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        match self.read_batch() {
            Ok(batch) => batch.map(Ok),
            Err(error) => {
                self.failed = matches!(error, FrameError::Io(_));
                Some(Err(error))
            }
        }
    }
}

/// What [`BatchReader::read_line`] found.
enum Line {
    /// A line within the limit, in the reader's buffer.
    Complete,
    /// A line over the limit, discarded.
    TooLong,
}

/// Why a framed line could not be read as a batch.
#[derive(Debug)]
pub enum FrameError {
    /// Reading from the stream failed.
    Io(io::Error),
    /// The line exceeded the memory-protection cap and was not parsed. The caller must log this
    /// loudly (ING-3), not drop it silently.
    LineTooLong {
        /// The limit, in bytes.
        limit: usize,
    },
    /// The line was not a valid batch: not JSON, an unsupported schema version, or not matching
    /// the schema.
    Invalid(ValidationError),
}

impl fmt::Display for FrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "reading a batch failed: {error}"),
            Self::LineTooLong { limit } => {
                write!(formatter, "line exceeds the limit of {limit} bytes")
            }
            Self::Invalid(error) => write!(formatter, "line is not a valid batch: {error}"),
        }
    }
}

impl std::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::LineTooLong { .. } => None,
            Self::Invalid(error) => Some(error),
        }
    }
}

impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Why a producer did not get a response to its request.
#[derive(Debug)]
pub enum ResponseError {
    /// Reading failed, or timed out ([`ResponseError::is_timeout`]).
    Io(io::Error),
    /// The app closed the connection without answering, such as an app from before requests
    /// after it stored the batch and shut down, or one that rejected an over-cap line.
    Closed,
    /// The response line exceeded the memory-protection cap.
    LineTooLong {
        /// The limit, in bytes.
        limit: usize,
    },
    /// The response was written with a schema version this producer does not accept: the app is
    /// newer or much older.
    UnsupportedVersion {
        /// The version the app wrote.
        version: u64,
    },
    /// The line is not a response: not JSON, or not matching the response's structure.
    Invalid(serde_json::Error),
}

impl ResponseError {
    /// Whether the read timed out: the socket's read timeout passed with no response. A Unix
    /// socket on macOS reports it as `WouldBlock`, elsewhere as `TimedOut`.
    #[must_use]
    pub fn is_timeout(&self) -> bool {
        matches!(
            self,
            Self::Io(error)
                if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
        )
    }
}

impl fmt::Display for ResponseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) if self.is_timeout() => {
                write!(formatter, "no response in time: {error}")
            }
            Self::Io(error) => write!(formatter, "reading a response failed: {error}"),
            Self::Closed => write!(formatter, "the app closed the connection without answering"),
            Self::LineTooLong { limit } => {
                write!(formatter, "response exceeds the limit of {limit} bytes")
            }
            Self::UnsupportedVersion { version } => {
                write!(
                    formatter,
                    "response schema version {version} is not supported; "
                )?;
                if crate::OLDEST_SUPPORTED_SCHEMA_VERSION == crate::SCHEMA_VERSION {
                    write!(
                        formatter,
                        "this producer accepts version {}",
                        crate::SCHEMA_VERSION
                    )
                } else {
                    write!(
                        formatter,
                        "this producer accepts versions {} to {}",
                        crate::OLDEST_SUPPORTED_SCHEMA_VERSION,
                        crate::SCHEMA_VERSION
                    )
                }
            }
            Self::Invalid(error) => write!(formatter, "line is not a valid response: {error}"),
        }
    }
}

impl std::error::Error for ResponseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Invalid(error) => Some(error),
            Self::Closed | Self::LineTooLong { .. } | Self::UnsupportedVersion { .. } => None,
        }
    }
}
