//! Pinned projects (PRD 07 FR-5b): the project cards the user pinned on Home, in the order they
//! were pinned. Each is keyed by the project folder as Home groups sessions by it (the card's id:
//! the folder the backend resolved, under the repository's main worktree, else the folder as
//! reported).
//!
//! The user sets them; they are not derived from events, so a rebuild leaves them alone, and
//! retention never deletes them: a pinned project stays pinned when it has no session left.

use nakama_schema::Timestamp;
use rusqlite::{Connection, params};

use super::{Store, StoreError, micros};

/// The longest project key kept, in bytes: far past any real path (macOS's own limit is 1,024),
/// so only a value that is not a folder is refused.
pub const MAX_PROJECT_BYTES: usize = 4096;

/// A project's key as stored: the folder as written, without trailing slashes (the root stays
/// `/`). That is the rule Home writes a card's id by (`projectKey` in the app's
/// `screens/home/projects.ts`), so a pin always matches its card. Spaces are kept: a folder's name
/// may start or end with one. `None` when it is not an absolute folder path (anything before the
/// leading `/`, a space included, makes it relative), has a NUL, or is longer than
/// [`MAX_PROJECT_BYTES`].
#[must_use]
pub fn project_key(project: &str) -> Option<String> {
    if !project.starts_with('/') || project.contains('\0') || project.len() > MAX_PROJECT_BYTES {
        return None;
    }
    let key = project.trim_end_matches('/');
    Some(if key.is_empty() {
        "/".to_owned()
    } else {
        key.to_owned()
    })
}

/// One pinned project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedProject {
    /// The project's folder, as Home keys its card.
    pub project: String,
    /// When it was pinned.
    pub pinned_at: Timestamp,
}

impl Store {
    /// Every pinned project, the first pinned first.
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn pinned_projects(&self) -> Result<Vec<PinnedProject>, StoreError> {
        pinned_in(&self.conn)
    }

    /// Pins `project` ([`project_key`]) after every project already pinned, and returns every
    /// pinned project. A project already pinned keeps its place.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidProject`] when `project` is not an absolute folder path; on a
    /// database error. Nothing changes then.
    pub fn pin_project(&mut self, project: &str) -> Result<Vec<PinnedProject>, StoreError> {
        let key =
            project_key(project).ok_or_else(|| StoreError::InvalidProject(project.to_owned()))?;
        let now = self.now();
        let tx = self.write()?;
        tx.execute(
            "INSERT INTO pinned_projects (project, pinned_at_us) VALUES (?1, ?2)
             ON CONFLICT (project) DO NOTHING",
            params![key, micros(now)],
        )?;
        let pinned = pinned_in(&tx)?;
        tx.commit()?;
        Ok(pinned)
    }

    /// Unpins `project` ([`project_key`]), and returns every pinned project. Pinned again
    /// later, it goes last.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidProject`] when `project` is not an absolute folder path; on a
    /// database error. Nothing changes then.
    pub fn unpin_project(&mut self, project: &str) -> Result<Vec<PinnedProject>, StoreError> {
        let key =
            project_key(project).ok_or_else(|| StoreError::InvalidProject(project.to_owned()))?;
        let tx = self.write()?;
        tx.execute(
            "DELETE FROM pinned_projects WHERE project = ?1",
            params![key],
        )?;
        let pinned = pinned_in(&tx)?;
        tx.commit()?;
        Ok(pinned)
    }
}

fn pinned_in(conn: &Connection) -> Result<Vec<PinnedProject>, StoreError> {
    let mut statement =
        conn.prepare("SELECT project, pinned_at_us FROM pinned_projects ORDER BY seq")?;
    let rows = statement.query_map([], |row| {
        let at: i64 = row.get(1)?;
        Ok(PinnedProject {
            project: row.get(0)?,
            pinned_at: Timestamp::from_micros(u64::try_from(at).unwrap_or(0)),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
