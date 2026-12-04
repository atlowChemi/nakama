//! Reading a transcript file as it grows.
//!
//! Claude Code only appends to a transcript. [`Tail`] remembers how far it read and, on each
//! [`Tail::read`], reads what was appended since, up to [`MAX_BYTES_PER_READ`] at a time, so a
//! long file is read over several calls and the caller can stop between them. A last line without
//! its newline is held back until the rest is written. A line longer than [`MAX_LINE_BYTES`] is
//! left unread and reported as [`Chunk::Oversized`].
//!
//! The file being replaced (another file at the path), cut short, or rewritten (its start, or the
//! byte before where reading resumes, no longer what was read) makes the next read a reset:
//! everything is read again from the start. The file is only read; nothing from it is kept beyond
//! the line being handed out.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

use super::item::Unavailable;

/// How many bytes of the file's start are kept, to notice it rewritten in place.
const HEAD_BYTES: usize = 256;
/// How many bytes are read at a time.
const CHUNK_BYTES: usize = 256 * 1024;
/// The most bytes one [`Tail::read`] reads; the rest waits for the next call.
pub const MAX_BYTES_PER_READ: usize = 8 * 1024 * 1024;
/// The longest line handed out. Longer lines are skipped unread ([`Chunk::Oversized`]).
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;

/// What a [`Tail::read`] hands out, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chunk<'a> {
    /// The file was replaced, cut short or rewritten: what was read before no longer holds, and
    /// every line follows again from the start.
    Reset,
    /// One complete line, without its newline.
    Line {
        /// The line.
        line: &'a [u8],
        /// Where it starts, in bytes from the start of the file.
        at: u64,
    },
    /// One complete line whose start was read by an earlier call: `line[resumed_at..]` was written
    /// after it. When the writer crashed mid-line and started a new line, the joined line is not
    /// valid, and `line[resumed_at..]` alone may be.
    Rejoined {
        /// The whole line.
        line: &'a [u8],
        /// Where the bytes this call read begin.
        resumed_at: usize,
        /// Where the line starts, in bytes from the start of the file.
        at: u64,
    },
    /// A line longer than [`MAX_LINE_BYTES`], skipped.
    Oversized,
}

/// How far a [`Tail::read`] got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Everything written so far was read.
    Done,
    /// It stopped at [`MAX_BYTES_PER_READ`]; more is waiting.
    More,
}

/// Follows one transcript file.
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    max_line: usize,
    file: Option<File>,
    identity: Option<(u64, u64)>,
    offset: u64,
    partial: Vec<u8>,
    /// Where the partial line starts in the file.
    partial_at: u64,
    /// The partial line is past [`Self::max_line`]: drop bytes until its newline.
    oversized: bool,
    head: Vec<u8>,
    /// The last byte read, at `offset - 1`.
    last: Option<u8>,
    read_before: bool,
}

impl Tail {
    /// Follows the file at `path`, from its start.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_line: MAX_LINE_BYTES,
            file: None,
            identity: None,
            offset: 0,
            partial: Vec::new(),
            partial_at: 0,
            oversized: false,
            head: Vec::new(),
            last: None,
            read_before: false,
        }
    }

    /// Skips lines longer than `bytes` instead of [`MAX_LINE_BYTES`].
    #[must_use]
    pub fn with_max_line(mut self, bytes: usize) -> Self {
        self.max_line = bytes;
        self
    }

    /// The followed path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Hands each complete line appended since the last read to `handle`, after a
    /// [`Chunk::Reset`] when the file is no longer the one read before.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the file is gone or cannot be read; what was read before still holds,
    /// and a later read picks up where this one could not.
    pub fn read(&mut self, mut handle: impl FnMut(Chunk<'_>)) -> Result<Progress, Unavailable> {
        let metadata = match fs::metadata(&self.path) {
            Ok(metadata) if metadata.is_file() => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.file = None;
                return Err(Unavailable::Missing);
            }
            Ok(_) | Err(_) => return Err(Unavailable::Unreadable),
        };
        let identity = (metadata.dev(), metadata.ino());
        let mut reset = false;
        if self.file.is_none() || self.identity != Some(identity) {
            let file = File::open(&self.path).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => Unavailable::Missing,
                _ => Unavailable::Unreadable,
            })?;
            reset = self.identity.is_some_and(|known| known != identity);
            self.file = Some(file);
            self.identity = Some(identity);
        }
        if metadata.len() < self.offset || !self.unchanged()? {
            reset = true;
        }
        if reset {
            self.offset = 0;
            self.partial.clear();
            self.oversized = false;
            self.head.clear();
            self.last = None;
            if self.read_before {
                handle(Chunk::Reset);
            }
        }
        self.read_before = true;
        self.read_appended(&mut handle)
    }

    /// Whether the bytes kept from the last read are still in the file: its start, and the byte
    /// before where reading resumes.
    fn unchanged(&self) -> Result<bool, Unavailable> {
        let Some(file) = &self.file else {
            return Ok(true);
        };
        let same = |at: u64, expected: &[u8]| -> Result<bool, Unavailable> {
            let mut now = vec![0; expected.len()];
            match file.read_exact_at(&mut now, at) {
                Ok(()) => Ok(now == expected),
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
                Err(_) => Err(Unavailable::Unreadable),
            }
        };
        if !self.head.is_empty() && !same(0, &self.head)? {
            return Ok(false);
        }
        match self.last {
            Some(last) if self.offset > 0 => same(self.offset - 1, &[last]),
            _ => Ok(true),
        }
    }

    fn read_appended(
        &mut self,
        handle: &mut impl FnMut(Chunk<'_>),
    ) -> Result<Progress, Unavailable> {
        let Some(file) = &self.file else {
            return Ok(Progress::Done);
        };
        let mut buffer = vec![0; CHUNK_BYTES];
        let mut budget = MAX_BYTES_PER_READ;
        // Where this call's bytes begin in a line an earlier call started.
        let mut resumed_at = (!self.partial.is_empty()).then_some(self.partial.len());
        loop {
            if budget == 0 {
                return Ok(Progress::More);
            }
            let want = budget.min(CHUNK_BYTES);
            let count = match file.read_at(&mut buffer[..want], self.offset) {
                Ok(0) => return Ok(Progress::Done),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Unavailable::Unreadable),
            };
            budget -= count;
            let chunk = &buffer[..count];
            let chunk_at = self.offset;
            if self.head.len() < HEAD_BYTES && self.offset == self.head.len() as u64 {
                let take = (HEAD_BYTES - self.head.len()).min(count);
                self.head.extend_from_slice(&chunk[..take]);
            }
            self.offset += count as u64;
            self.last = chunk.last().copied();
            let mut start = 0;
            for index in newlines(chunk) {
                let piece = &chunk[start..index];
                let piece_at = chunk_at + start as u64;
                start = index + 1;
                if std::mem::take(&mut self.oversized)
                    || self.partial.len() + piece.len() > self.max_line
                {
                    self.partial.clear();
                    resumed_at = None;
                    handle(Chunk::Oversized);
                    continue;
                }
                if self.partial.is_empty() {
                    handle(Chunk::Line {
                        line: piece,
                        at: piece_at,
                    });
                } else {
                    self.partial.extend_from_slice(piece);
                    let at = self.partial_at;
                    match resumed_at.take() {
                        Some(resumed_at) => handle(Chunk::Rejoined {
                            line: &self.partial,
                            resumed_at,
                            at,
                        }),
                        None => handle(Chunk::Line {
                            line: &self.partial,
                            at,
                        }),
                    }
                    self.partial.clear();
                }
                resumed_at = None;
            }
            let rest = &chunk[start..];
            if self.oversized || self.partial.len() + rest.len() > self.max_line {
                self.partial.clear();
                self.oversized = true;
            } else {
                if self.partial.is_empty() {
                    self.partial_at = chunk_at + start as u64;
                }
                self.partial.extend_from_slice(rest);
            }
        }
    }
}

/// The positions of every newline in `bytes`.
fn newlines(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .map(|(index, _)| index)
}
