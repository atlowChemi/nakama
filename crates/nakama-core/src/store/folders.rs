//! Saved folder answers (PRD 07 FR-5): which repository each project folder was found in, so a
//! session whose folder was deleted since (a worktree removed after its session) keeps its card
//! across restarts. [`FolderMemory`] is the [`Memory`] the app's [`Worktrees`] keeps them in.
//!
//! The answers live in a database of their own, [`FOLDERS_FILE`] next to the session database,
//! with its own migrations (the same rules as the session database's: appended only, a newer
//! database is refused). A file of its own, because the resolver threads write it while the
//! ingest server writes the session database: neither ever waits for the other's lock. It holds
//! a cache, not the source of truth: losing it only loses the cards of folders that are gone.
//!
//! Only folders in a repository have a row; a folder found in none has its row deleted. Each
//! statement waits at most [`BUSY_TIMEOUT`] for a lock, then is skipped, so a locked file never
//! holds up the resolver threads for long.
//!
//! TODO(ING-6): when retention deletes sessions, delete the rows of folders no stored session
//! names any more; until then the file only grows, by one short row per project folder.
//!
//! [`Worktrees`]: crate::worktree::Worktrees

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, create_private_dir, migrations};
use crate::worktree::{Memory, Saved};

/// The folder database's file name, next to [`super::DATABASE_FILE`].
pub const FOLDERS_FILE: &str = "folders.db";

/// How long a statement waits for another connection's lock before it is skipped: the resolver
/// threads share one connection, and a lookup or save is never worth holding them up for.
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);

/// Version 1: one row per absolute project folder in a repository, with its last definite
/// answer.
const V1: &str = "
CREATE TABLE folders (
    -- The project folder as the agent reported it.
    folder          TEXT    NOT NULL PRIMARY KEY,
    -- worktree::Resolution: the grouping key (the main worktree, symlinks resolved), the path
    -- shown, the linked worktree's name and branch, and whether the folder was in a repository.
    repository_key  TEXT    NOT NULL,
    repository_path TEXT    NOT NULL,
    worktree        TEXT,
    branch          TEXT,
    in_repository   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
";

/// The folder database's migrations, oldest first.
const MIGRATIONS: &[&str] = &[V1];

/// Saved folder answers in [`FOLDERS_FILE`], opened on first use, on a resolver thread.
///
/// When the database cannot be opened (or is locked by another connection meanwhile), the reason
/// is logged, and nothing is recalled or saved for [`REOPEN_AFTER`]: folders that are there still
/// resolve from the disk.
#[derive(Debug)]
pub struct FolderMemory {
    path: Option<PathBuf>,
    conn: Mutex<Opened>,
}

#[derive(Debug)]
enum Opened {
    NotYet,
    Open(Connection),
    /// Opening failed; tried again from this instant.
    Failed(Instant),
}

/// How long after a failed open the database is opened again.
const REOPEN_AFTER: Duration = Duration::from_secs(60);

impl FolderMemory {
    /// The answers in the database at `path`, created on first use (with its folder, mode 0700).
    #[must_use]
    pub const fn at(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            conn: Mutex::new(Opened::NotYet),
        }
    }

    /// Answers in memory only, for tests.
    #[must_use]
    pub const fn in_memory() -> Self {
        Self {
            path: None,
            conn: Mutex::new(Opened::NotYet),
        }
    }

    /// Runs `step` with the connection, opening it first if need be. `None` when it cannot be
    /// opened, or `step` failed; failures are logged.
    fn with<T>(&self, step: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Option<T> {
        // A panic mid-statement leaves SQLite's state consistent: each write is one statement.
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let due = match *conn {
            Opened::NotYet => true,
            Opened::Open(_) => false,
            Opened::Failed(retry) => Instant::now() >= retry,
        };
        if due {
            *conn = match open(self.path.as_deref()) {
                Ok(opened) => Opened::Open(opened),
                Err(error) => {
                    tracing::warn!(%error, "the saved folder answers could not be opened");
                    Opened::Failed(Instant::now() + REOPEN_AFTER)
                }
            };
        }
        let Opened::Open(conn) = &*conn else {
            return None;
        };
        step(conn)
            .inspect_err(|error| tracing::warn!(%error, "saved folder answers: a step failed"))
            .ok()
    }
}

fn open(path: Option<&Path>) -> Result<Connection, StoreError> {
    let mut conn = match path {
        Some(path) => {
            if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                create_private_dir(dir)?;
            }
            Connection::open(path)?
        }
        None => Connection::open_in_memory()?,
    };
    conn.busy_timeout(BUSY_TIMEOUT)?;
    migrations::run(&mut conn, MIGRATIONS)?;
    Ok(conn)
}

/// `path` as stored: only UTF-8 paths are saved.
fn text(path: &Path) -> Option<&str> {
    path.to_str()
}

impl Memory for FolderMemory {
    fn recall(&self, folder: &Path) -> Option<Saved> {
        let folder = text(folder)?;
        self.with(|conn| {
            Ok(conn
                .query_row(
                    "SELECT repository_key, repository_path, worktree, branch, in_repository
                     FROM folders WHERE folder = ?1",
                    params![folder],
                    |row| {
                        Ok(Saved {
                            key: PathBuf::from(row.get::<_, String>(0)?),
                            path: PathBuf::from(row.get::<_, String>(1)?),
                            worktree: row.get(2)?,
                            branch: row.get(3)?,
                            repository: row.get(4)?,
                        })
                    },
                )
                .optional()?)
        })
        .flatten()
    }

    fn remember(&self, folder: &Path, saved: &Saved) {
        let (Some(folder), Some(key), Some(path)) =
            (text(folder), text(&saved.key), text(&saved.path))
        else {
            return;
        };
        self.with(|conn| {
            conn.execute(
                "INSERT INTO folders
                     (folder, repository_key, repository_path, worktree, branch, in_repository)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (folder) DO UPDATE SET
                     repository_key = excluded.repository_key,
                     repository_path = excluded.repository_path,
                     worktree = excluded.worktree,
                     branch = excluded.branch,
                     in_repository = excluded.in_repository",
                params![
                    folder,
                    key,
                    path,
                    saved.worktree,
                    saved.branch,
                    saved.repository
                ],
            )?;
            Ok(())
        });
    }

    fn forget(&self, folder: &Path) {
        let Some(folder) = text(folder) else {
            return;
        };
        self.with(|conn| {
            conn.execute("DELETE FROM folders WHERE folder = ?1", params![folder])?;
            Ok(())
        });
    }
}
