//! Reading a transcript file as it grows.
//!
//! Claude Code only appends to a transcript. [`Tail`] remembers how far it read and, on each
//! [`Tail::read`], reads what was appended since. A last line without its newline is held back
//! until the rest is written. The file being replaced (another file at the path), cut short, or
//! rewritten from the start makes the next read a reset: everything is read again from the start.
//! The file is only read; nothing from it is kept beyond the line being handed out.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

/// How many bytes of the file's start are kept, to notice it rewritten in place.
const HEAD_BYTES: usize = 256;
/// How many bytes are read at a time.
const CHUNK_BYTES: usize = 256 * 1024;

/// Why a transcript cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// There is no file at the path.
    Missing,
    /// The file is there but cannot be read.
    Unreadable,
}

/// What a [`Tail::read`] hands out, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chunk<'a> {
    /// The file was replaced, cut short or rewritten: what was read before no longer holds, and
    /// every line follows again from the start.
    Reset,
    /// One complete line, without its newline.
    Line(&'a [u8]),
}

/// Follows one transcript file.
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    file: Option<File>,
    identity: Option<(u64, u64)>,
    offset: u64,
    partial: Vec<u8>,
    head: Vec<u8>,
    read_before: bool,
}

impl Tail {
    /// Follows the file at `path`, from its start.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            file: None,
            identity: None,
            offset: 0,
            partial: Vec::new(),
            head: Vec::new(),
            read_before: false,
        }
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
    pub fn read(&mut self, mut handle: impl FnMut(Chunk<'_>)) -> Result<(), Unavailable> {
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
        if metadata.len() < self.offset || !self.head_unchanged()? {
            reset = true;
        }
        if reset {
            self.offset = 0;
            self.partial.clear();
            self.head.clear();
            if self.read_before {
                handle(Chunk::Reset);
            }
        }
        self.read_before = true;
        self.read_appended(&mut handle)
    }

    /// Whether the file still starts as it did when it was first read.
    fn head_unchanged(&self) -> Result<bool, Unavailable> {
        let Some(file) = &self.file else {
            return Ok(true);
        };
        if self.head.is_empty() {
            return Ok(true);
        }
        let mut now = vec![0; self.head.len()];
        match file.read_exact_at(&mut now, 0) {
            Ok(()) => Ok(now == self.head),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(_) => Err(Unavailable::Unreadable),
        }
    }

    fn read_appended(&mut self, handle: &mut impl FnMut(Chunk<'_>)) -> Result<(), Unavailable> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut buffer = vec![0; CHUNK_BYTES];
        loop {
            let count = match file.read_at(&mut buffer, self.offset) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Unavailable::Unreadable),
            };
            let chunk = &buffer[..count];
            if self.head.len() < HEAD_BYTES && self.offset == self.head.len() as u64 {
                let take = (HEAD_BYTES - self.head.len()).min(count);
                self.head.extend_from_slice(&chunk[..take]);
            }
            self.offset += count as u64;
            let mut start = 0;
            for (index, _) in chunk.iter().enumerate().filter(|(_, b)| **b == b'\n') {
                if self.partial.is_empty() {
                    handle(Chunk::Line(&chunk[start..index]));
                } else {
                    self.partial.extend_from_slice(&chunk[start..index]);
                    handle(Chunk::Line(&self.partial));
                    self.partial.clear();
                }
                start = index + 1;
            }
            self.partial.extend_from_slice(&chunk[start..]);
        }
    }
}
