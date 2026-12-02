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

    /// Pins `project` after every project already pinned, and returns every pinned project. A
    /// project already pinned keeps its place; a blank one is not pinned.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing changes then.
    pub fn pin_project(&mut self, project: &str) -> Result<Vec<PinnedProject>, StoreError> {
        let now = self.now();
        let tx = self.write()?;
        if !project.trim().is_empty() {
            tx.execute(
                "INSERT INTO pinned_projects (project, pinned_at_us) VALUES (?1, ?2)
                 ON CONFLICT (project) DO NOTHING",
                params![project, micros(now)],
            )?;
        }
        let pinned = pinned_in(&tx)?;
        tx.commit()?;
        Ok(pinned)
    }

    /// Unpins `project`, and returns every pinned project. Pinned again later, it goes last.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing changes then.
    pub fn unpin_project(&mut self, project: &str) -> Result<Vec<PinnedProject>, StoreError> {
        let tx = self.write()?;
        tx.execute(
            "DELETE FROM pinned_projects WHERE project = ?1",
            params![project],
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
