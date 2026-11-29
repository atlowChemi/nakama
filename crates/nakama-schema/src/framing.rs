//! Newline-delimited JSON framing for producer-to-app batches (PRD 02 FR-9, spec question Q2).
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
//! Request and response framing (permission decisions, MCP relays) arrives with SCH-4.

use std::fmt;
use std::io::{self, BufRead, Write};

use crate::batch::Batch;
use crate::limits::MAX_LINE_BYTES;
use crate::validate::{ValidationError, validate_batch};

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
        self.line.clear();
        let mut too_long = false;
        let mut read_any = false;
        loop {
            let available = match self.reader.fill_buf() {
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
                if self.line.len() + chunk.len() > self.max_line_bytes + 1 {
                    // Keep reading to the end of the line, but stop buffering it. One spare byte
                    // allows for a trailing `\r`.
                    too_long = true;
                    self.line.clear();
                } else {
                    self.line.extend_from_slice(chunk);
                }
            }
            self.reader.consume(consumed);
            if done {
                break;
            }
        }
        let without_cr = self.line.strip_suffix(b"\r").unwrap_or(&self.line).len();
        if too_long || without_cr > self.max_line_bytes {
            return Ok(Some(Line::TooLong));
        }
        Ok(Some(Line::Complete))
    }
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
