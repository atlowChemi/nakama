//! The store's side of retention (ING-6, PRD 03 FR-7): deleting old events and ended sessions in
//! small batches, each its own short transaction, and returning freed pages to the file system.
//! The rules and their schedule live in [`crate::retention`]. Each batch is safe to repeat, so one
//! that finds the database busy past the busy timeout is retried ([`retry_busy`]).

use nakama_schema::{SessionKey, Timestamp};
use rusqlite::{OptionalExtension, params};

use super::{Store, StoreError, base, micros, retry_busy, source_from_name, source_name};
use crate::reducer::SessionState;

/// What one bounded `incremental_vacuum` step did ([`Store::vacuum_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VacuumStep {
    /// Free pages before the step.
    pub before: u64,
    /// Free pages left after it.
    pub after: u64,
}

impl VacuumStep {
    /// Pages the step returned to the file system.
    #[must_use]
    pub const fn freed(self) -> u64 {
        self.before.saturating_sub(self.after)
    }
}

/// The batch size as an SQLite integer.
fn limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

impl Store {
    /// Deletes up to `limit` of the oldest events older than `before`, in one transaction, and
    /// marks their sessions as trimmed, so a rebuild starts them from their stored facts. Returns
    /// how many were deleted: fewer than `limit` when none older are left.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing is deleted then.
    pub fn delete_events_before(
        &mut self,
        before: Timestamp,
        limit: usize,
    ) -> Result<usize, StoreError> {
        retry_busy(|| self.delete_events_before_once(before, limit))
    }

    fn delete_events_before_once(
        &mut self,
        before: Timestamp,
        limit: usize,
    ) -> Result<usize, StoreError> {
        let tx = self.write()?;
        let (before, limit) = (micros(before), self::limit(limit));
        tx.execute(
            "WITH batch AS (
                 SELECT source, session_id FROM events
                 WHERE timestamp_us < ?1 ORDER BY timestamp_us, seq LIMIT ?2
             )
             UPDATE sessions SET events_trimmed = 1
             WHERE events_trimmed = 0 AND EXISTS (
                 SELECT 1 FROM batch
                 WHERE batch.source = sessions.source AND batch.session_id = sessions.session_id
             )",
            params![before, limit],
        )?;
        let deleted = tx.execute(
            "DELETE FROM events WHERE seq IN (
                 SELECT seq FROM events
                 WHERE timestamp_us < ?1 ORDER BY timestamp_us, seq LIMIT ?2
             )",
            params![before, limit],
        )?;
        tx.commit()?;
        Ok(deleted)
    }

    /// Deletes up to `limit` of `key`'s events, oldest first, in one transaction, and marks the
    /// session as trimmed. Returns how many were deleted. Used before deleting an ended session,
    /// so its row goes in a short transaction of its own.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing is deleted then.
    pub fn delete_session_events(
        &mut self,
        key: &SessionKey,
        limit: usize,
    ) -> Result<usize, StoreError> {
        retry_busy(|| self.delete_session_events_once(key, limit))
    }

    fn delete_session_events_once(
        &mut self,
        key: &SessionKey,
        limit: usize,
    ) -> Result<usize, StoreError> {
        let tx = self.write()?;
        let deleted = tx.execute(
            "DELETE FROM events WHERE seq IN (
                 SELECT seq FROM events WHERE source = ?1 AND session_id = ?2
                 ORDER BY seq LIMIT ?3
             )",
            params![source_name(key.source), key.id, self::limit(limit)],
        )?;
        if deleted > 0 {
            base::mark_trimmed(&tx, key)?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Up to `limit` sessions that have been Ended since before `before`, longest ago first.
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn ended_before(
        &self,
        before: Timestamp,
        limit: usize,
    ) -> Result<Vec<SessionKey>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT source, session_id FROM sessions
             WHERE status = 'ended' AND COALESCE(ended_at_us, status_since_us) < ?1
             ORDER BY COALESCE(ended_at_us, status_since_us), source, session_id
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![micros(before), self::limit(limit)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut keys = Vec::new();
        for row in rows {
            let (source, id) = row?;
            if let Some(source) = source_from_name(&source) {
                keys.push(SessionKey { source, id });
            }
        }
        Ok(keys)
    }

    /// Deletes each of `keys` that is still Ended since before `before` (an event may have
    /// resumed it since it was picked): its remaining events, its row and its rows of the host
    /// session index, all in one transaction. Returns the sessions deleted.
    ///
    /// Delete most of a session's events first ([`Store::delete_session_events`]), so this
    /// transaction stays short.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing is deleted then.
    pub fn delete_ended_sessions(
        &mut self,
        keys: &[SessionKey],
        before: Timestamp,
    ) -> Result<Vec<SessionKey>, StoreError> {
        let tx = self.write()?;
        let mut deleted = Vec::new();
        for key in keys {
            let (source, id) = (source_name(key.source), key.id.as_str());
            let due = tx
                .query_row(
                    "SELECT 1 FROM sessions
                     WHERE source = ?1 AND session_id = ?2 AND status = 'ended'
                       AND COALESCE(ended_at_us, status_since_us) < ?3",
                    params![source, id, micros(before)],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !due {
                continue;
            }
            for sql in [
                "DELETE FROM events WHERE source = ?1 AND session_id = ?2",
                "DELETE FROM sessions WHERE source = ?1 AND session_id = ?2",
                "DELETE FROM session_hosts WHERE source = ?1 AND session_id = ?2",
                "DELETE FROM session_children WHERE source = ?1 AND session_id = ?2",
            ] {
                tx.execute(sql, params![source, id])?;
            }
            deleted.push(key.clone());
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Every session that is not Ended and whose newest event is older than `before`, silent
    /// longest first.
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored state cannot be read.
    pub fn silent_since(&self, before: Timestamp) -> Result<Vec<SessionState>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT state FROM sessions WHERE status != 'ended' AND last_event_at_us < ?1
             ORDER BY last_event_at_us, source, session_id",
        )?;
        let rows = statement.query_map([micros(before)], |row| row.get::<_, String>(0))?;
        rows.map(|state| Ok(serde_json::from_str(&state?)?))
            .collect()
    }

    /// Free pages in the database file: pages retention emptied, not yet returned to the file
    /// system.
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn free_pages(&self) -> Result<u64, StoreError> {
        let pages: i64 = self
            .conn
            .pragma_query_value(None, "freelist_count", |row| row.get(0))?;
        Ok(u64::try_from(pages).unwrap_or(0))
    }

    /// Returns at most `pages` free pages to the file system (`PRAGMA incremental_vacuum`), in a
    /// write transaction of its own, so a step holds the write lock only briefly. The file
    /// shrinks once the write-ahead log is checkpointed. Does nothing in a database created
    /// without `auto_vacuum = INCREMENTAL`.
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn vacuum_step(&mut self, pages: u32) -> Result<VacuumStep, StoreError> {
        let before = self.free_pages()?;
        if before > 0 && pages > 0 {
            retry_busy(|| {
                // Takes the write lock up front, so it waits for the ingest writer like any batch.
                let tx = self.write()?;
                {
                    // Each step of the statement frees pages, so it is run to completion.
                    let mut statement =
                        tx.prepare(&format!("PRAGMA incremental_vacuum({pages})"))?;
                    let mut rows = statement.query([])?;
                    while rows.next()?.is_some() {}
                }
                tx.commit()?;
                Ok(())
            })?;
        }
        Ok(VacuumStep {
            before,
            after: self.free_pages()?,
        })
    }
}
