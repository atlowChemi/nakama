//! Why a plan or an apply could not go ahead. Nothing is written when one is returned, except as
//! [`Integration::apply`](super::Integration::apply) describes for a failure halfway.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::json_edit::{EditError, ParseError};
use super::managed::HookBlock;

/// An installer error, typed so the review screen can say what is wrong with which file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum InstallError {
    /// The file has comments or trailing commas. Claude Code's files must be strict JSON, so
    /// Connect refuses it and writes nothing (spec question Q37).
    NotStrictJson { path: PathBuf, error: ParseError },
    /// The file is not valid JSON (or is empty, or starts with a byte order mark).
    InvalidJson { path: PathBuf, error: ParseError },
    /// The file is not UTF-8.
    NotUtf8 { path: PathBuf },
    /// The JSON is valid but a value Nakama edits has an unexpected shape (`"hooks"` is not an
    /// object, say), or holds a duplicate key.
    UnexpectedShape { path: PathBuf, error: EditError },
    /// The path is not a regular file (a directory, a socket), or a symbolic link to one.
    NotAFile { path: PathBuf },
    /// The path is a symbolic link whose target does not exist. Nakama does not create files
    /// through a dangling link.
    DanglingSymlink { path: PathBuf },
    /// The file changed since the plan was made (PRD 05 FR-1): plan again and show the new
    /// preview. Nothing was written.
    Changed { path: PathBuf },
    /// The stored install marker cannot be read.
    Marker { path: PathBuf, message: String },
    /// A repair would change more than Nakama's own entries: the file is not as Nakama left it
    /// (spec question Q38). Nothing was written; only a Connect, after the user reviews its diff,
    /// may write it (PRD 05 FR-2, FR-6).
    Unexpected { path: PathBuf, reason: String },
    /// Claude Code would not run Nakama's hooks: a managed policy or the user's settings block
    /// them (PRD 05 FR-7). Connect writes nothing. `path` is the file that sets the first block.
    HooksBlocked {
        path: PathBuf,
        blocks: Vec<HookBlock>,
    },
    /// The last launch made this same repair, and something changed the file back since. Nakama
    /// does not repair it again on every launch; nothing was written.
    Recurring { path: PathBuf },
    /// Nakama runs from a place that goes away (a disk image, an App Translocation copy), so
    /// Connect would point the hooks at a helper that disappears. `path` is that helper. Nothing
    /// is written; Connect works once Nakama runs from Applications.
    TemporaryLocation { path: PathBuf },
    /// Reading or writing failed.
    Io {
        path: PathBuf,
        kind: io::ErrorKind,
        message: String,
    },
}

impl InstallError {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        move |error| Self::Io {
            path: path.to_owned(),
            kind: error.kind(),
            message: error.to_string(),
        }
    }

    pub(crate) fn parse(path: &Path, error: ParseError) -> Self {
        let path = path.to_owned();
        if error.is_jsonc() {
            Self::NotStrictJson { path, error }
        } else {
            Self::InvalidJson { path, error }
        }
    }

    pub(crate) fn edit(path: &Path) -> impl FnOnce(EditError) -> Self + '_ {
        move |error| Self::UnexpectedShape {
            path: path.to_owned(),
            error,
        }
    }

    /// The file the error is about.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::NotStrictJson { path, .. }
            | Self::InvalidJson { path, .. }
            | Self::NotUtf8 { path }
            | Self::UnexpectedShape { path, .. }
            | Self::NotAFile { path }
            | Self::DanglingSymlink { path }
            | Self::Changed { path }
            | Self::Marker { path, .. }
            | Self::Unexpected { path, .. }
            | Self::HooksBlocked { path, .. }
            | Self::Recurring { path }
            | Self::TemporaryLocation { path }
            | Self::Io { path, .. } => path,
        }
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path().display();
        match self {
            Self::NotStrictJson { error, .. } => write!(
                f,
                "{path} is not plain JSON (line {}, column {}): remove comments and trailing \
                 commas first",
                error.line, error.column
            ),
            Self::InvalidJson { error, .. } => write!(
                f,
                "{path} is not valid JSON (line {}, column {}): {:?}",
                error.line, error.column, error.kind
            ),
            Self::NotUtf8 { .. } => write!(f, "{path} is not UTF-8 text"),
            Self::UnexpectedShape { error, .. } => write!(f, "{path}: {error}"),
            Self::NotAFile { .. } => write!(f, "{path} is not a regular file"),
            Self::DanglingSymlink { .. } => {
                write!(f, "{path} is a symbolic link to a file that does not exist")
            }
            Self::Changed { .. } => write!(f, "{path} changed since the preview"),
            Self::Marker { message, .. } => write!(f, "install marker {path}: {message}"),
            Self::Unexpected { reason, .. } => {
                write!(
                    f,
                    "{path} is not as Nakama left it ({reason}), so it was not repaired"
                )
            }
            Self::HooksBlocked { blocks, .. } => {
                let why: Vec<String> = blocks.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "{}. Nakama's hooks would not run, so Claude Code was not connected",
                    why.join("; ")
                )
            }
            Self::Recurring { .. } => write!(
                f,
                "Nakama repaired {path} at the last launch, and something changed it back, so it \
                 was not repaired again"
            ),
            Self::TemporaryLocation { .. } => write!(
                f,
                "Nakama is running from a temporary location ({path}); move it to Applications \
                 first, then connect from there"
            ),
            Self::Io { message, .. } => write!(f, "{path}: {message}"),
        }
    }
}

impl std::error::Error for InstallError {}
