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

/// The condition on a `sessions` row that it has been Ended since before the parameter `param`:
/// since before Nakama stored its end (`ended_seen_us`), so a producer's clock cannot shorten it.
fn ended_before(param: &str) -> String {
    format!("status = 'ended' AND ended_seen_us < {param}")
}

/// Sources this build knows, as stored: a row of another is never picked, so it cannot fill a
/// batch. A test checks it names every [`nakama_schema::Source`].
pub(super) const KNOWN_SOURCES: &str = "source IN ('claude-code', 'opencode')";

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
    /// session as trimmed, while the session is still Ended since before `before`: once an event
    /// resumed it, nothing more is deleted. Returns how many were deleted. Used before deleting
    /// an ended session, so its row goes in a short transaction of its own.
    ///
    /// # Errors
    ///
    /// On a database error. Nothing is deleted then.
    pub fn delete_session_events(
        &mut self,
        key: &SessionKey,
        before: Timestamp,
        limit: usize,
    ) -> Result<usize, StoreError> {
        retry_busy(|| self.delete_session_events_once(key, before, limit))
    }

    fn delete_session_events_once(
        &mut self,
        key: &SessionKey,
        before: Timestamp,
        limit: usize,
    ) -> Result<usize, StoreError> {
        let tx = self.write()?;
        let deleted = tx.execute(
            &format!(
                "DELETE FROM events WHERE seq IN (
                     SELECT seq FROM events WHERE source = ?1 AND session_id = ?2
                     ORDER BY seq LIMIT ?3
                 ) AND EXISTS (
                     SELECT 1 FROM sessions
                     WHERE source = ?1 AND session_id = ?2 AND {}
                 )",
                ended_before("?4")
            ),
            params![
                source_name(key.source),
                key.id,
                self::limit(limit),
                micros(before)
            ],
        )?;
        if deleted > 0 {
            base::mark_trimmed(&tx, key)?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Up to `limit` sessions that have been Ended since before `before` (since before Nakama
    /// stored their end), longest ago first.
    ///
    /// # Errors
    ///
    /// On a database error.
    pub fn ended_before(
        &self,
        before: Timestamp,
        limit: usize,
    ) -> Result<Vec<SessionKey>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT source, session_id FROM sessions
             WHERE {} AND {KNOWN_SOURCES}
             ORDER BY ended_seen_us, source, session_id
             LIMIT ?2",
            ended_before("?1")
        ))?;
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
    /// The host sessions each one reported, and when it first did, stay in
    /// `deleted_host_reports` while their host session holds another session, so a session
    /// nested in it stays nested once its owner is gone ([`super::links`]).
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
            let state: Option<String> = tx
                .query_row(
                    &format!(
                        "SELECT state FROM sessions
                         WHERE source = ?1 AND session_id = ?2 AND {}",
                        ended_before("?3")
                    ),
                    params![source, id, micros(before)],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(state) = state else {
                continue;
            };
            // The host sessions it reported, kept for ownership ([`super::links`]).
            let state: SessionState = serde_json::from_str(&state)?;
            for (host, at) in &state.facts().host_reports {
                tx.execute(
                    "INSERT INTO deleted_host_reports
                         (host_session_id, source, session_id, first_us, first_precedence)
                     VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
                    params![host, source, id, micros(at.timestamp()), at.precedence()],
                )?;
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
        // Ownership only matters while a host session still has a session.
        if !deleted.is_empty() {
            tx.execute(
                "DELETE FROM deleted_host_reports WHERE host_session_id NOT IN (
                     SELECT host_session_id FROM session_hosts
                 )",
                [],
            )?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Every session that is not Ended and was last heard from at or before `before`, silent
    /// longest first, with when it was last heard from: its newest event's time, never later
    /// than when that event was stored.
    ///
    /// # Errors
    ///
    /// On a database error, or when a stored state cannot be read.
    pub fn silent_since(
        &self,
        before: Timestamp,
    ) -> Result<Vec<(SessionState, Timestamp)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT state, last_event_at_us FROM sessions
             WHERE status != 'ended' AND last_event_at_us <= ?1
             ORDER BY last_event_at_us, source, session_id",
        )?;
        let rows = statement.query_map([micros(before)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        rows.map(|row| {
            let (state, heard) = row?;
            let heard = Timestamp::from_micros(u64::try_from(heard).unwrap_or(0));
            Ok((serde_json::from_str(&state)?, heard))
        })
        .collect()
    }

    /// Copies what the write-ahead log holds into the database, without waiting for any lock
    /// (`PRAGMA wal_checkpoint(PASSIVE)`), so the next commit past the log's limit, often the
    /// ingest server's, has little to copy. Best effort: a failure is logged and skipped.
    pub fn checkpoint(&self) {
        let checkpoint = self
            .conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()));
        if let Err(error) = checkpoint {
            tracing::debug!(%error, "a retention checkpoint was skipped");
        }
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
