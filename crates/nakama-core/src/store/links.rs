//! Links between sessions through the host app's session ids (Claude Desktop's `local_<uuid>`).
//!
//! A session started from another one reports two halves, in either order:
//!
//! - the child's events carry its host session id (`host_session_id`);
//! - the parent's starting call carries the same id as `tool.finished`'s `child_session`.
//!
//! The store indexes both halves in `session_hosts` (host id → the sessions that carried it) and
//! `session_children` (host id → the sessions whose call started it), and links the two as soon as
//! it holds both: when the child's host id first arrives, from the parents already indexed, and on
//! every starting call, to the children already indexed. One host session can hold several
//! sessions (`/clear` starts a new one in the same process); each of them is linked.
//!
//! The same steps run while replaying the events ([`super::Store::replay`]), on an index in
//! memory, so a rebuilt `sessions` table equals the stored one and the rebuilt index equals the
//! stored index.

use std::collections::HashMap;

use nakama_schema::{EventBody, SessionEvent, SessionKey};
use rusqlite::{Connection, params};

use super::{StoreError, load_session, source_name};
use crate::reducer::{OrderKey, SessionState};

/// Where the two halves of a link are looked up, and the sessions they point at loaded.
pub(super) trait Index {
    /// Records that `key` carried `host`. Whether it is new.
    fn add_host(&mut self, host: &str, key: &SessionKey) -> Result<bool, StoreError>;
    /// Records that `parent` started `host`.
    fn add_child(&mut self, host: &str, parent: &SessionKey) -> Result<(), StoreError>;
    /// The sessions that carried `host`, in key order.
    fn sessions_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// The sessions that started `host`, in key order.
    fn parents_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// A session's current state.
    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError>;
}

/// Indexes `event`'s halves of any link and resolves the links they complete. `state` is the
/// event's session, already reduced; it is linked in place. Returns the other sessions whose state
/// changed (children of a starting call), for the caller to save.
pub(super) fn link(
    index: &mut impl Index,
    event: &SessionEvent,
    state: &mut SessionState,
) -> Result<Vec<SessionState>, StoreError> {
    let key = event.session.clone();
    if let Some(host) = non_blank(event.host_session_id.as_deref())
        && index.add_host(host, &key)?
    {
        for parent in index.parents_of(host)? {
            if parent == key {
                continue;
            }
            let Some(parent_state) = index.load(&parent)? else {
                continue;
            };
            if let Some(started) = parent_state.facts().child_sessions.get(host)
                && let (Some(child), Some(at)) = (started.get(), started.key())
            {
                state.link_parent(&parent, child.title.clone(), at);
            }
        }
    }

    let mut changed = Vec::new();
    if let EventBody::ToolFinished(body) = &event.body
        && let Some(started) = &body.child_session
        && let Some(host) = non_blank(Some(&started.host_session_id))
    {
        index.add_child(host, &key)?;
        let at = OrderKey::of(event);
        for child in index.sessions_of(host)? {
            if child == key {
                continue;
            }
            if let Some(mut child_state) = index.load(&child)?
                && child_state.link_parent(&key, started.title.clone(), at)
            {
                changed.push(child_state);
            }
        }
    }
    Ok(changed)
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

    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
        load_session(self.0, key)
    }
}

/// The index in memory, for a replay: the sessions replayed so far and both tables.
#[derive(Debug, Default)]
pub(super) struct MemoryIndex {
    pub(super) sessions: HashMap<SessionKey, SessionState>,
    pub(super) hosts: HashMap<String, Vec<SessionKey>>,
    pub(super) children: HashMap<String, Vec<SessionKey>>,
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

    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError> {
        Ok(self.sessions.get(key).cloned())
    }
}

impl MemoryIndex {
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
