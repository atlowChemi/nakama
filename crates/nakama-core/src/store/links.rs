//! Links between sessions through the host app's session ids (Claude Desktop's `local_<uuid>`).
//!
//! A session started from another one reports two halves, in either order:
//!
//! - the child's events carry its host session id (`host_session_id`);
//! - the parent's starting call carries the same id as `tool.finished`'s `child_session`.
//!
//! The store indexes both halves in `session_hosts` (host id → the sessions that report it as
//! their own, [`SessionState::host_session_id`]) and `session_children` (host id → the sessions
//! whose call started it). Whenever an event changes either side of a host session, the store
//! recomputes every session in it ([`recompute`]):
//!
//! - **Whose host session it is.** Every process of a Desktop session carries its id, and so does
//!   every process started from its shell (a `claude -p`, a background job), which inherits the
//!   variable. A session counts as the host session's own when it reported the id first (the
//!   oldest event carrying it) or when it was started anew in it by `/clear` (its
//!   `session.started` source is `clear`). Any other session reporting the id is nested: its host
//!   session id and title are ignored, and it is not linked. A session whose start was never seen
//!   is not taken for a `/clear` successor.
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

/// The `session.started` source of a session started anew in its host session.
const CLEAR: &str = "clear";

/// Where the two halves of a link are looked up, and the sessions they point at loaded.
pub(super) trait Index {
    /// Records that `key` reports `host` as its own. Whether it is new.
    fn add_host(&mut self, host: &str, key: &SessionKey) -> Result<bool, StoreError>;
    /// Forgets that `key` reports `host`.
    fn remove_host(&mut self, host: &str, key: &SessionKey) -> Result<(), StoreError>;
    /// Records that `parent` started `host`.
    fn add_child(&mut self, host: &str, parent: &SessionKey) -> Result<(), StoreError>;
    /// The sessions that report `host`, in key order.
    fn sessions_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// The sessions that started `host`, in key order.
    fn parents_of(&self, host: &str) -> Result<Vec<SessionKey>, StoreError>;
    /// A session's current state.
    fn load(&self, key: &SessionKey) -> Result<Option<SessionState>, StoreError>;
}

/// What decides a session's place in its host session.
fn host_inputs(state: &SessionState) -> (Option<&str>, Option<OrderKey>, Option<&str>) {
    (
        state.host_session_id(),
        state.host_since(),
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
    let old_host = before.and_then(SessionState::host_session_id);
    let new_host = state.host_session_id();
    if let Some(old) = old_host
        && Some(old) != new_host
    {
        // Resumed in another host session: it no longer counts in the old one.
        index.remove_host(old, &key)?;
        hosts.push(old.to_owned());
    }
    if let Some(host) = new_host {
        let added = index.add_host(host, &key)?;
        if added || before.map(host_inputs) != Some(host_inputs(state)) {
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

    let mut sessions = Vec::new();
    for key in index.sessions_of(host)? {
        if let Some(state) = get(&key, current, changed)?
            && state.host_session_id() == Some(host)
        {
            sessions.push(state);
        }
    }
    let first = sessions
        .iter()
        .min_by(|a, b| {
            a.host_since()
                .cmp(&b.host_since())
                .then_with(|| key_order(a.key(), b.key()))
        })
        .map(|state| state.key().clone());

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
        let own = first.as_ref() == Some(state.key()) || state.start_source() == Some(CLEAR);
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

    fn remove_host(&mut self, host: &str, key: &SessionKey) -> Result<(), StoreError> {
        self.0.execute(
            "DELETE FROM session_hosts
             WHERE host_session_id = ?1 AND source = ?2 AND session_id = ?3",
            params![host, source_name(key.source), key.id],
        )?;
        Ok(())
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

    fn remove_host(&mut self, host: &str, key: &SessionKey) -> Result<(), StoreError> {
        if let Some(keys) = self.hosts.get_mut(host) {
            keys.retain(|other| other != key);
            if keys.is_empty() {
                self.hosts.remove(host);
            }
        }
        Ok(())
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
