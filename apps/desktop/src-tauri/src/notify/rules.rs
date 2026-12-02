//! When a notification is posted or taken back, and what it says (PRD 06 FR-6, spec questions Q52
//! and Q53). Pure: [`super`] feeds it the change events and hands what it decides to the
//! notification center.
//!
//! - **One per wait.** Each open attention of a Needs you session is one wait, told apart by its
//!   session, its agent (the main agent or a sub-agent) and when it started (`since`). The reducer
//!   decides what a wait is (HKH-3): a reminder joins the wait it reminds of, so it keeps its
//!   `since`, and a newer wait of the same agent replaces the older one.
//! - **Never twice.** Per session and agent, the newest `since` announced is kept, and only a wait
//!   that started later is announced. So a wait seen again (any later change of its session, the
//!   ignore list hiding and showing it again) is never announced again, nor is a wait whose first
//!   request arrived late and moved its `since` earlier.
//! - **Only waits that start while Nakama runs.** A wait that started before Nakama did (an older
//!   wait reported in a session's first change after launch, or seen in the startup listing) is
//!   not announced: the menu bar count shows it.
//! - **Quiet while the window is focused.** A wait that starts while Nakama's window has focus is
//!   not posted, since the window shows it, and counts as announced.
//! - **Taken back when it ends.** A posted notification is withdrawn once its wait closes, its
//!   session stops needing the user, the ignore list hides it, or retention deletes it, so
//!   Notification Center only holds waits that are still open.
//! - **Idle, Working and Ended never notify**, and ignored sessions never reach here: the change
//!   events carry only visible sessions, and hidden ones by key.

use std::collections::{HashMap, HashSet};

use nakama_schema::{AttentionRequest, QuestionOrigin, SessionKey, Source, Timestamp};

use crate::sessions::{Attention, SessionStatus, SessionSummary, SessionsChanged};

/// How many session and agent marks are kept. A mark is a few dozen bytes; when there are more,
/// the oldest half by `since` goes, so a long-running app stays bounded.
pub const MAX_MARKS: usize = 4096;

/// The longest body, in characters: Notification Center shows about four lines.
pub const MAX_BODY: usize = 240;

/// The longest title or subtitle, in characters.
pub const MAX_TITLE: usize = 80;

/// What a session is called when it has no title and no project folder, as Home names it.
pub const UNTITLED: &str = "Untitled session";

/// One notification to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The request identifier: the wait's id ([`wait_id`]), so posting it again replaces it.
    pub id: String,
    /// The thread identifier: the session, so Notification Center groups its notifications.
    pub thread: String,
    /// The session's name.
    pub title: String,
    /// The project folder, when the title is the session's own.
    pub subtitle: Option<String>,
    /// What the session asks.
    pub body: String,
    /// The session a click opens.
    pub session: SessionKey,
}

/// What to do with the notification center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Post a notification.
    Post(Notice),
    /// Withdraw these notifications, delivered or pending, by request identifier.
    Withdraw(Vec<String>),
}

/// A source as the session routes and request identifiers write it.
#[must_use]
pub const fn source_name(source: Source) -> &'static str {
    match source {
        Source::ClaudeCode => "claude-code",
        Source::OpenCode => "opencode",
    }
}

/// The source named `name` by [`source_name`].
#[must_use]
pub fn source_named(name: &str) -> Option<Source> {
    [Source::ClaudeCode, Source::OpenCode]
        .into_iter()
        .find(|&source| source_name(source) == name)
}

/// The thread identifier of a session: `<source>:<id>`.
#[must_use]
pub fn thread_id(key: &SessionKey) -> String {
    format!("{}:{}", source_name(key.source), key.id)
}

/// The session a thread identifier ([`thread_id`]) names.
#[must_use]
pub fn session_for_thread(thread: &str) -> Option<SessionKey> {
    let (source, id) = thread.split_once(':')?;
    if id.is_empty() {
        return None;
    }
    Some(SessionKey {
        source: source_named(source)?,
        id: id.to_owned(),
    })
}

/// The request identifier of a wait: `<source>:<id>/<agent>/<since>`, where the agent is empty for
/// the main agent and `since` is in microseconds.
#[must_use]
pub fn wait_id(key: &SessionKey, agent_id: Option<&str>, since: Timestamp) -> String {
    format!(
        "{}/{}/{}",
        thread_id(key),
        agent_id.unwrap_or_default(),
        since.as_micros()
    )
}

fn attention_id(key: &SessionKey, attention: &Attention) -> String {
    wait_id(key, attention.agent_id.as_deref(), attention.since)
}

/// The waits of `session` that are open: all its attentions while it needs the user, else none.
fn open_waits(session: &SessionSummary) -> &[Attention] {
    if session.status == SessionStatus::NeedsYou {
        &session.attentions
    } else {
        &[]
    }
}

/// A mark: one session's agent (`None` for the main agent).
type Mark = (SessionKey, Option<String>);

/// The rules' state.
#[derive(Debug)]
pub struct Rules {
    /// When Nakama started: older waits are not announced.
    started: Timestamp,
    /// Per session and agent, the newest `since` announced or passed over.
    announced: HashMap<Mark, Timestamp>,
    /// Per session, the notifications posted and not withdrawn yet.
    posted: HashMap<SessionKey, HashSet<String>>,
}

impl Rules {
    /// Rules for an app that started at `started`.
    #[must_use]
    pub fn new(started: Timestamp) -> Self {
        Self {
            started,
            announced: HashMap::new(),
            posted: HashMap::new(),
        }
    }

    /// What to do after a change event, with the window `focused` or not.
    pub fn changed(&mut self, changed: &SessionsChanged, focused: bool) -> Vec<Action> {
        let mut withdraw = Vec::new();
        let mut actions = Vec::new();
        for session in &changed.sessions {
            let waits = open_waits(session);
            let open: HashSet<String> = waits
                .iter()
                .map(|attention| attention_id(&session.key, attention))
                .collect();
            withdraw.extend(self.withdraw_closed(&session.key, &open));
            for attention in waits {
                if self.announce(&session.key, attention) && !focused {
                    let notice = notice(session, attention);
                    self.posted
                        .entry(session.key.clone())
                        .or_default()
                        .insert(notice.id.clone());
                    actions.push(Action::Post(notice));
                }
            }
        }
        for key in &changed.hidden {
            withdraw.extend(self.withdraw_closed(key, &HashSet::new()));
        }
        self.trim();
        if !withdraw.is_empty() {
            withdraw.sort();
            actions.insert(0, Action::Withdraw(withdraw));
        }
        actions
    }

    /// What to do after retention deleted `keys`.
    pub fn removed(&mut self, keys: &[SessionKey]) -> Vec<Action> {
        let mut withdraw: Vec<String> = keys
            .iter()
            .flat_map(|key| self.withdraw_closed(key, &HashSet::new()))
            .collect();
        if withdraw.is_empty() {
            return Vec::new();
        }
        withdraw.sort();
        vec![Action::Withdraw(withdraw)]
    }

    /// Takes the startup listing and the notifications Notification Center still holds from an
    /// earlier run (`delivered`, by request identifier). Those whose wait is still open are kept,
    /// and withdrawn once it closes; the rest are withdrawn now. Waits open at startup are never
    /// announced (they started before Nakama did), so they are only marked.
    pub fn restored(&mut self, sessions: &[SessionSummary], delivered: &[String]) -> Vec<Action> {
        let mut open = HashMap::new();
        for session in sessions {
            for attention in open_waits(session) {
                open.insert(attention_id(&session.key, attention), &session.key);
                self.mark(&session.key, attention);
            }
        }
        let mut withdraw = Vec::new();
        for id in delivered {
            match open.get(id) {
                Some(&key) => {
                    self.posted
                        .entry(key.clone())
                        .or_default()
                        .insert(id.clone());
                }
                // Posted by this run, whose own rules withdraw it.
                None if self.posted.values().any(|ids| ids.contains(id)) => {}
                None => withdraw.push(id.clone()),
            }
        }
        self.trim();
        if withdraw.is_empty() {
            return Vec::new();
        }
        withdraw.sort();
        vec![Action::Withdraw(withdraw)]
    }

    /// Whether `attention` is a new wait to announce; marks it either way.
    fn announce(&mut self, key: &SessionKey, attention: &Attention) -> bool {
        let new = self
            .announced
            .get(&(key.clone(), attention.agent_id.clone()))
            .is_none_or(|&announced| attention.since > announced);
        self.mark(key, attention);
        new && attention.since >= self.started
    }

    fn mark(&mut self, key: &SessionKey, attention: &Attention) {
        let mark = self
            .announced
            .entry((key.clone(), attention.agent_id.clone()))
            .or_insert(attention.since);
        *mark = (*mark).max(attention.since);
    }

    /// Takes the session's posted notifications that are not in `open` off the posted list, and
    /// returns them.
    fn withdraw_closed(&mut self, key: &SessionKey, open: &HashSet<String>) -> Vec<String> {
        let Some(posted) = self.posted.get_mut(key) else {
            return Vec::new();
        };
        let closed: Vec<String> = posted.difference(open).cloned().collect();
        for id in &closed {
            posted.remove(id);
        }
        if posted.is_empty() {
            self.posted.remove(key);
        }
        closed
    }

    /// Keeps the marks bounded: past [`MAX_MARKS`], the newest half by `since` stays.
    fn trim(&mut self) {
        if self.announced.len() <= MAX_MARKS {
            return;
        }
        let mut since: Vec<Timestamp> = self.announced.values().copied().collect();
        since.sort_unstable();
        let keep_from = since[since.len() - MAX_MARKS / 2];
        self.announced
            .retain(|_, &mut announced| announced >= keep_from);
    }

    /// How many marks are kept.
    #[cfg(test)]
    pub fn marks(&self) -> usize {
        self.announced.len()
    }
}

/// Cuts `text` to `max` characters, ending with `…` when it was longer, after folding every run of
/// whitespace (line breaks included) into one space.
fn clip(text: &str, max: usize) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.chars().count() <= max {
        return folded;
    }
    let mut clipped: String = folded.chars().take(max.saturating_sub(1)).collect();
    clipped.truncate(clipped.trim_end().len());
    clipped.push('…');
    clipped
}

/// Text that is not blank, trimmed.
fn present(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// The project folder's name, as Home's card shows it: the last part of its path.
fn project_name(session: &SessionSummary) -> Option<String> {
    let path = session
        .project
        .as_ref()
        .map(|project| project.path.as_str())
        .or(session.project_dir.as_deref())
        .or(session.cwd.as_deref())?;
    let name = std::path::Path::new(path).file_name()?.to_str()?;
    present(Some(name)).map(str::to_owned)
}

/// What the session asks (Q52's proposal).
#[must_use]
pub fn ask(attention: &Attention) -> String {
    let text = match &attention.request {
        AttentionRequest::Permission {
            tool_name,
            summary,
            message,
        } => match (present(tool_name.as_deref()), present(summary.as_deref())) {
            (Some(tool), Some(summary)) => format!("Permission for {tool}: {summary}"),
            (Some(tool), None) => format!("Permission for {tool}"),
            (None, _) => present(message.as_deref())
                .unwrap_or("Asks for permission")
                .to_owned(),
        },
        AttentionRequest::Question {
            origin, question, ..
        } => {
            let question = present(Some(question)).unwrap_or("Asked a question");
            match (origin, present(attention.mcp_server.as_deref())) {
                (QuestionOrigin::McpElicitation, Some(server)) => format!("{server}: {question}"),
                _ => question.to_owned(),
            }
        }
    };
    let text = match attention.agent_id {
        Some(_) => format!("Sub-agent · {text}"),
        None => text,
    };
    clip(&text, MAX_BODY)
}

/// The notification for one wait of `session` (Q52's proposal): the session's title, else its
/// project folder's name, with the project folder under a title of its own, and the ask.
#[must_use]
pub fn notice(session: &SessionSummary, attention: &Attention) -> Notice {
    let project = project_name(session);
    let (title, subtitle) = match (present(session.title.as_deref()), project) {
        (Some(title), project) => (title.to_owned(), project),
        (None, Some(project)) => (project, None),
        (None, None) => (UNTITLED.to_owned(), None),
    };
    Notice {
        id: attention_id(&session.key, attention),
        thread: thread_id(&session.key),
        title: clip(&title, MAX_TITLE),
        subtitle: subtitle.map(|subtitle| clip(&subtitle, MAX_TITLE)),
        body: ask(attention),
        session: session.key.clone(),
    }
}

#[cfg(test)]
mod tests;
