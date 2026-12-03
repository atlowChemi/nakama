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
//! It also keeps where each session started outside any repository was placed (`placements`, spec
//! question Q83), for the app: only
//! sessions that joined another folder's repository than their project folder's have a row. The
//! placement text carries its own format number, which the app reads first (its
//! `sessions::PLACEMENT_FORMAT`), so a change of shape needs no migration here.
//!
//! Retention (ING-6) keeps the file small: the app forgets the placement of each session
//! retention deletes ([`FolderMemory::forget_placement`]), and after each pass that deleted
//! sessions drops the rows of folders no stored session names any more
//! ([`FolderMemory::retain_folders`]).
//!
//! [`Worktrees`]: crate::worktree::Worktrees

use std::collections::HashSet;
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
    -- shown, and the linked worktree's name and branch. A folder in no repository has no row.
    repository_key  TEXT    NOT NULL,
    repository_path TEXT    NOT NULL,
    worktree        TEXT,
    branch          TEXT
) STRICT, WITHOUT ROWID;
";

/// Version 2: where each Claude Desktop session was placed on Home, so a restart puts it there
/// again (PRD 07 FR-5).
const V2: &str = "
CREATE TABLE placements (
    -- The session's key, as JSON (nakama_schema::SessionKey).
    session   TEXT NOT NULL PRIMARY KEY,
    -- Where it was placed, as JSON (the app's sessions::Joined).
    placement TEXT NOT NULL
) STRICT, WITHOUT ROWID;
";

/// The folder database's migrations, oldest first.
const MIGRATIONS: &[&str] = &[V1, V2];

/// Saved folder answers in [`FOLDERS_FILE`], opened on first use, on a resolver thread.
///
/// When the database cannot be opened, the reason is logged, and nothing is recalled or saved
/// until it is opened again, [`REOPEN_AFTER`] later; folders that are there still resolve from the
/// disk. Once open, a statement that finds the file locked waits at most [`BUSY_TIMEOUT`], then
/// that one lookup or save is skipped.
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

impl FolderMemory {
    /// Every saved placement, as (session, placement) JSON pairs. Empty when the database cannot
    /// be read.
    #[must_use]
    pub fn placements(&self) -> Vec<(String, String)> {
        self.with(|conn| {
            let mut statement = conn.prepare("SELECT session, placement FROM placements")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap_or_default()
    }

    /// Saves `session`'s placement, replacing any saved before.
    pub fn save_placement(&self, session: &str, placement: &str) {
        self.with(|conn| {
            conn.execute(
                "INSERT INTO placements (session, placement) VALUES (?1, ?2)
                 ON CONFLICT (session) DO UPDATE SET placement = excluded.placement",
                params![session, placement],
            )?;
            Ok(())
        });
    }

    /// Drops `session`'s saved placement.
    pub fn forget_placement(&self, session: &str) {
        self.with(|conn| {
            conn.execute(
                "DELETE FROM placements WHERE session = ?1",
                params![session],
            )?;
            Ok(())
        });
    }
}

impl FolderMemory {
    /// Deletes the saved answer of every folder not in `keep`: the folders stored sessions still
    /// name. Returns how many were deleted; 0 when the database cannot be read.
    pub fn retain_folders(&self, keep: &HashSet<String>) -> usize {
        self.with(|conn| {
            let saved: Vec<String> = {
                let mut statement = conn.prepare("SELECT folder FROM folders")?;
                let rows = statement.query_map([], |row| row.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let mut deleted = 0;
            for folder in saved.iter().filter(|folder| !keep.contains(*folder)) {
                deleted +=
                    conn.execute("DELETE FROM folders WHERE folder = ?1", params![folder])?;
            }
            Ok(deleted)
        })
        .unwrap_or(0)
    }
}

impl Memory for FolderMemory {
    fn recall(&self, folder: &Path) -> Option<Saved> {
        let folder = text(folder)?;
        self.with(|conn| {
            Ok(conn
                .query_row(
                    "SELECT repository_key, repository_path, worktree, branch
                     FROM folders WHERE folder = ?1",
                    params![folder],
                    |row| {
                        Ok(Saved {
                            key: PathBuf::from(row.get::<_, String>(0)?),
                            path: PathBuf::from(row.get::<_, String>(1)?),
                            worktree: row.get(2)?,
                            branch: row.get(3)?,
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
                     (folder, repository_key, repository_path, worktree, branch)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (folder) DO UPDATE SET
                     repository_key = excluded.repository_key,
                     repository_path = excluded.repository_path,
                     worktree = excluded.worktree,
                     branch = excluded.branch",
                params![folder, key, path, saved.worktree, saved.branch],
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
