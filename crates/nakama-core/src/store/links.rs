//! Links between sessions through the host app's session ids (Claude Desktop's `local_<uuid>`).
//!
//! A session started from another one reports two halves, in either order:
//!
//! - the child's events carry its host session id (`host_session_id`);
//! - the parent's starting call carries the same id as `tool.finished`'s `child_session`.
//!
//! The store indexes both halves in `session_hosts` (host id → every session an event of which
//! carried it, even one that has since moved on) and `session_children` (host id → the sessions
//! whose call started it). Whenever an event changes either side of a host session, the store
//! recomputes every session in it ([`recompute`]):
//!
//! - **Whose host session it is.** Every process of a Desktop session carries its id, and so does
//!   every process started from its shell (a `claude -p`, a background job), which inherits the
//!   variable. The host session's owner is the session that reported the id first, over all
//!   history ([`SessionState::first_reported`]): it stays the owner after it moves to another host
//!   session, so a nested session is never promoted because the owner left. Nor once retention
//!   deleted it: a deleted session's first reports stay in `deleted_host_reports` while its host
//!   session holds another session, and count here. A session that
//!   reports the id as its own ([`SessionState::host_session_id`]) belongs to the host session
//!   when it is the owner, or when Desktop started it there under a new session id: its
//!   `session.started` source is `clear` (`/clear`) or `resume` (Desktop resuming a session, such
//!   as after the app restarts). Any other session reporting the id (`startup`, or a start never
//!   seen) is nested: its host session id and title are ignored, and it is not linked. A
//!   `claude -p --resume` run from a session's shell would pass for a successor; that is rarer
//!   than Desktop resuming its sessions, which a `clear`-only rule would leave unlinked.
//! - **The parent.** The host session's own sessions are linked to the session whose call started
//!   the host session, the newest such call winning.
//!
//! The result depends only on the events, not on the order they arrived in. The same steps run
//! while replaying the events ([`super::Store::replay`]), on an index in memory, so a rebuilt
//! `sessions` table equals the stored one and the rebuilt index equals the stored index.

use std::collections::HashMap;

use nakama_schema::{EventBody, SessionEvent, SessionKey};
use rusqlite::{Connection, params};

use super::{StoreError, load_session, source_name};
use crate::reducer::{HostLink, OrderKey, ParentLink, SessionState};

/// The `session.started` sources of a session Desktop started anew in an existing host session.
const SUCCESSOR_SOURCES: [&str; 2] = ["clear", "resume"];

/// Where the two halves of a link are looked up, and the sessions they point at loaded.
pub(super) trait Index {
    /// Records that an event of `key` carried `host`. Whether it is new.
    fn add_host(&mut self, host: &str, key: &SessionKey) -> Result<bool, StoreError>;
    /// Records that `parent` started `host`.
    fn add_child(&mut self, host: &str, parent: &SessionKey) -> Result<(), StoreError>;
    /// The sessions an event of which carried `host`, in key order.
    fn sessions_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// The sessions that started `host`, in key order.
    fn parents_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// Deleted sessions that reported `host`, with the key of their first report.
    fn deleted_reports(&self, host: &str) -> Result<Vec<(OrderKey, SessionKey)>, StoreError>;
    /// A session's current state.
    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError>;
}

/// What decides a session's place in host session `host`.
fn host_inputs<'a>(
    state: &'a SessionState,
    host: &str,
) -> (Option<&'a str>, Option<OrderKey>, Option<&'a str>) {
    (
        state.host_session_id(),
        state.first_reported(host),
        state.start_source(),
    )
}

/// Indexes `event`'s halves of any link and recomputes the host sessions it changed. `before` is
/// the event's session as it was before the event, `state` as it is after; `state` is updated in
/// place. Returns the other sessions whose state changed, for the caller to save.
pub(super) fn link(
    index: &mut impl Index,
    event: &SessionEvent,
    before: Option<&SessionState>,
    state: &mut SessionState,
) -> Result<Vec<SessionState>, StoreError> {
    let key = state.key().clone();
    let mut hosts: Vec<String> = Vec::new();
    if let Some(host) = non_blank(event.host_session_id.as_deref()) {
        let added = index.add_host(host, &key)?;
        if added || before.map(|before| host_inputs(before, host)) != Some(host_inputs(state, host))
        {
            hosts.push(host.to_owned());
        }
    }
    if let EventBody::ToolFinished(body) = &event.body
        && let Some(started) = &body.child_session
        && let Some(host) = non_blank(Some(&started.host_session_id))
    {
        index.add_child(host, &key)?;
        hosts.push(host.to_owned());
    }

    let mut changed = Vec::new();
    let mut seen = Vec::new();
    for host in hosts {
        if !seen.contains(&host) {
            recompute(index, &host, state, &mut changed)?;
            seen.push(host);
        }
    }
    Ok(changed)
}

/// Recomputes the [`HostLink`] of every session that reports `host` (module docs). `current` is
/// the session being applied, newer than its stored state; `changed` holds the other sessions
/// changed so far, newer than theirs, and gains any this changes.
fn recompute(
    index: &impl Index,
    host: &str,
    current: &mut SessionState,
    changed: &mut Vec<SessionState>,
) -> Result<(), StoreError> {
    let get = |key: &SessionKey,
               current: &SessionState,
               changed: &[SessionState]|
     -> Result<Option<SessionState>, StoreError> {
        if key == current.key() {
            return Ok(Some(current.clone()));
        }
        if let Some(state) = changed.iter().find(|state| state.key() == key) {
            return Ok(Some(state.clone()));
        }
        index.load(key)
    };

    // Every session that ever reported `host`, for the owner; those that report it now, to set.
    let mut owner: Option<(OrderKey, SessionKey)> = None;
    let mut sessions = Vec::new();
    for key in index.sessions_of(host)? {
        let Some(state) = get(&key, current, changed)? else {
            continue;
        };
        // In key order, so an equal key keeps the first session.
        if let Some(at) = state.first_reported(host)
            && owner.as_ref().is_none_or(|(first, _)| at < *first)
        {
            owner = Some((at, key.clone()));
        }
        if state.host_session_id() == Some(host) {
            sessions.push(state);
        }
    }
    // A deleted session that reported it first still owns it, so a nested session stays nested.
    for (at, key) in index.deleted_reports(host)? {
        let earlier = owner.as_ref().is_none_or(|(first, owner)| {
            at < *first || (at == *first && key_order(&key, owner).is_lt())
        });
        if earlier {
            owner = Some((at, key));
        }
    }
    let first = owner.map(|(_, key)| key);

    // The newest call that started the host session; on a tie, the first parent in key order.
    let mut started: Option<(OrderKey, ParentLink)> = None;
    for parent in index.parents_of(host)? {
        let Some(parent_state) = get(&parent, current, changed)? else {
            continue;
        };
        if let Some(fact) = parent_state.facts().child_sessions.get(host)
            && let (Some(child), Some(at)) = (fact.get(), fact.key())
            && started.as_ref().is_none_or(|(newest, _)| at > *newest)
        {
            let link = ParentLink {
                key: parent,
                title: child.title.clone(),
            };
            started = Some((at, link));
        }
    }

    for mut state in sessions {
        let own = first.as_ref() == Some(state.key())
            || state
                .start_source()
                .is_some_and(|source| SUCCESSOR_SOURCES.contains(&source));
        let link = HostLink {
            nested: !own,
            parent: own
                .then(|| started.as_ref().map(|(_, link)| link.clone()))
                .flatten(),
        };
        if !state.set_host_link(link) {
            continue;
        }
        if state.key() == current.key() {
            *current = state;
        } else if let Some(slot) = changed.iter_mut().find(|other| other.key() == state.key()) {
            *slot = state;
        } else {
            changed.push(state);
        }
    }
    Ok(())
}

fn non_blank(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.trim().is_empty())
}

/// The order both indexes list sessions in: by source name, then id.
fn key_order(a: &SessionKey, b: &SessionKey) -> std::cmp::Ordering {
    source_name(a.source)
        .cmp(source_name(b.source))
        .then_with(|| a.id.cmp(&b.id))
}

/// The index in the database, inside the store's write transaction.
pub(super) struct SqlIndex<'a>(pub(super) &'a Connection);

impl SqlIndex<'_> {
    fn keys(&self, sql: &str, host: &str) -> Result<Vec<SessionKey>, StoreError> {
        let mut statement = self.0.prepare(sql)?;
        let rows = statement.query_map([host], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut keys = Vec::new();
        for row in rows {
            let (source, id) = row?;
            if let Some(source) = super::source_from_name(&source) {
                keys.push(SessionKey { source, id });
            }
        }
        keys.sort_by(key_order);
        Ok(keys)
    }
}

impl Index for SqlIndex<'_> {
    fn add_host(&mut self, host: &str, key: &SessionKey) -> Result<bool, StoreError> {
        let inserted = self.0.execute(
            "INSERT INTO session_hosts (host_session_id, source, session_id) VALUES (?1, ?2, ?3)
             ON CONFLICT DO NOTHING",
            params![host, source_name(key.source), key.id],
        )?;
        Ok(inserted > 0)
    }

    fn add_child(&mut self, host: &str, parent: &SessionKey) -> Result<(), StoreError> {
        self.0.execute(
            "INSERT INTO session_children (host_session_id, source, session_id)
             VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![host, source_name(parent.source), parent.id],
        )?;
        Ok(())
    }

    fn sessions_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError> {
        self.keys(
            "SELECT source, session_id FROM session_hosts WHERE host_session_id = ?1",
            host,
        )
    }

    fn parents_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError> {
        self.keys(
            "SELECT source, session_id FROM session_children WHERE host_session_id = ?1",
            host,
        )
    }

    fn deleted_reports(&self, host: &str) -> Result<Vec<(OrderKey, SessionKey)>, StoreError> {
        let mut statement = self.0.prepare(
            "SELECT source, session_id, first_us, first_precedence FROM deleted_host_reports
             WHERE host_session_id = ?1",
        )?;
        let rows = statement.query_map([host], read_deleted)?;
        let mut reports = Vec::new();
        for row in rows {
            reports.extend(row?);
        }
        Ok(reports)
    }

    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
        load_session(self.0, key)
    }
}

/// A row of `deleted_host_reports` (source, session id, first report); `None` for a source this
/// build does not know.
fn read_deleted(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<(OrderKey, SessionKey)>> {
    let Some(source) = super::source_from_name(&row.get::<_, String>(0)?) else {
        return Ok(None);
    };
    let at: i64 = row.get(2)?;
    let at = OrderKey::from_parts(
        nakama_schema::Timestamp::from_micros(u64::try_from(at).unwrap_or(0)),
        row.get(3)?,
    );
    Ok(Some((
        at,
        SessionKey {
            source,
            id: row.get(1)?,
        },
    )))
}

/// The index in memory, for a replay: the sessions replayed so far and both tables.
#[derive(Debug, Default)]
pub(super) struct MemoryIndex {
    pub(super) sessions: HashMap<SessionKey, SessionState>,
    pub(super) hosts: HashMap<String, Vec<SessionKey>>,
    pub(super) children: HashMap<String, Vec<SessionKey>>,
    /// `deleted_host_reports`, by host session: not derived from events, so read as stored.
    pub(super) deleted: HashMap<String, Vec<(OrderKey, SessionKey)>>,
}

/// Adds `key` to `host`'s list in `table`, kept in key order. Whether it is new.
fn add(table: &mut HashMap<String, Vec<SessionKey>>, host: &str, key: &SessionKey) -> bool {
    let keys = table.entry(host.to_owned()).or_default();
    match keys.binary_search_by(|probe| key_order(probe, key)) {
        Ok(_) => false,
        Err(at) => {
            keys.insert(at, key.clone());
            true
        }
    }
}

impl Index for MemoryIndex {
    fn add_host(&mut self, host: &str, key: &SessionKey) -> Result<bool, StoreError> {
        Ok(add(&mut self.hosts, host, key))
    }

    fn add_child(&mut self, host: &str, parent: &SessionKey) -> Result<(), StoreError> {
        add(&mut self.children, host, parent);
        Ok(())
    }

    fn sessions_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError> {
        Ok(self.hosts.get(host).cloned().unwrap_or_default())
    }

    fn parents_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError> {
        Ok(self.children.get(host).cloned().unwrap_or_default())
    }

    fn deleted_reports(&self, host: &str) -> Result<Vec<(OrderKey, SessionKey)>, StoreError> {
        Ok(self.deleted.get(host).cloned().unwrap_or_default())
    }

    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
        Ok(self.sessions.get(key).cloned())
    }
}

impl MemoryIndex {
    /// Reads the host sessions deleted sessions reported (`deleted_host_reports`), which a replay
    /// cannot rebuild.
    pub(super) fn load_deleted(&mut self, conn: &Connection) -> Result<(), StoreError> {
        let mut statement = conn.prepare(
            "SELECT source, session_id, first_us, first_precedence, host_session_id
             FROM deleted_host_reports",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(report) = read_deleted(row)? {
                self.deleted.entry(row.get(4)?).or_default().push(report);
            }
        }
        Ok(())
    }

    /// Adds the stored rows of the sessions whose events retention trimmed: the events that added
    /// them may be gone, so a replay would not add them again (spec question Q32). Returns the
    /// host sessions those rows name, for [`MemoryIndex::relink`] once the replay is done.
    pub(super) fn load_trimmed(&mut self, conn: &Connection) -> Result<Vec<String>, StoreError> {
        let mut hosts = Vec::new();
        for table in ["session_hosts", "session_children"] {
            let mut statement = conn.prepare(&format!(
                "SELECT t.host_session_id, t.source, t.session_id FROM {table} AS t
                 JOIN sessions AS s ON s.source = t.source AND s.session_id = t.session_id
                 WHERE s.events_trimmed = 1"
            ))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let host: String = row.get(0)?;
                let Some(source) = super::source_from_name(&row.get::<_, String>(1)?) else {
                    continue;
                };
                let key = SessionKey {
                    source,
                    id: row.get(2)?,
                };
                let rows = if table == "session_hosts" {
                    &mut self.hosts
                } else {
                    &mut self.children
                };
                add(rows, &host, &key);
                if !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
        Ok(hosts)
    }

    /// Recomputes the links of every session in `host` ([`recompute`]): for a host session whose
    /// sessions started from their stored facts, which no kept event may touch again.
    pub(super) fn relink(&mut self, host: &str) -> Result<(), StoreError> {
        let Some(mut current) = self
            .sessions_of(host)?
            .iter()
            .find_map(|key| self.sessions.get(key).cloned())
        else {
            return Ok(());
        };
        let mut changed = Vec::new();
        recompute(self, host, &mut current, &mut changed)?;
        for state in std::iter::once(current).chain(changed) {
            self.sessions.insert(state.key().clone(), state);
        }
        Ok(())
    }

    /// Writes both tables, replacing what they held.
    pub(super) fn save(&self, conn: &Connection) -> Result<(), StoreError> {
        conn.execute("DELETE FROM session_hosts", [])?;
        conn.execute("DELETE FROM session_children", [])?;
        let mut index = SqlIndex(conn);
        for (host, keys) in &self.hosts {
            for key in keys {
                index.add_host(host, key)?;
            }
        }
        for (host, keys) in &self.children {
            for key in keys {
                index.add_child(host, key)?;
            }
        }
        Ok(())
    }
}
