//! When a notification is posted or taken back, and what it says (PRD 06 FR-6, spec questions Q55
//! and Q56). Pure: [`super`] feeds it the change events and hands what it decides to the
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
//!   not announced: the menu bar count shows it. Past [`MAX_MARKS`] marks, the oldest half goes,
//!   and waits older than the ones kept count as older than Nakama.
//! - **Quiet while the window is focused.** A wait that starts while Nakama's window has focus is
//!   not posted, since the window shows it, and counts as announced.
//! - **Taken back when it ends.** A posted notification is withdrawn once its wait closes, its
//!   session stops needing the user, the ignore list hides it, or retention deletes it, so
//!   Notification Center only holds waits that are still open. Each notification belongs to its
//!   session and agent, and is matched to one of that agent's open waits: the one with its start,
//!   else one that started earlier (its start moved earlier: the same wait); a later start is a
//!   new wait. At launch, notifications an earlier run left are kept only while their wait is
//!   still open.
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

/// A session's agent: `None` for the main agent.
type Agent = Option<String>;

/// A mark: one session's agent.
type Mark = (SessionKey, Agent);

/// A notification on screen: its request identifier and the start of the wait it was posted for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Posted {
    id: String,
    since: Timestamp,
}

/// The wait `id` ([`wait_id`]) names: its session, agent and start.
fn parse_wait_id(id: &str) -> Option<(SessionKey, Agent, Timestamp)> {
    let mut parts = id.rsplitn(3, '/');
    let since = parts.next()?.parse().ok()?;
    let agent = parts.next()?;
    let key = session_for_thread(parts.next()?)?;
    let agent = (!agent.is_empty()).then(|| agent.to_owned());
    Some((key, agent, Timestamp::from_micros(since)))
}

/// Which of one agent's `posted` waits (by start) are still among its `open` ones (by start),
/// matched one to one. A posted wait matches an open wait with its own start first. Else it
/// matches the newest unmatched open wait that started before it: its first request arrived late
/// and moved its start earlier, which is still the same wait. A newer start is a new wait (an agent
/// asks one thing at a time, and a newer wait closes the older; HKH-3).
fn still_open(posted: &[Timestamp], open: &[Timestamp]) -> Vec<bool> {
    let mut matched = vec![false; posted.len()];
    let mut free = open.to_vec();
    for (index, since) in posted.iter().enumerate() {
        if let Some(at) = free.iter().position(|open| open == since) {
            free.swap_remove(at);
            matched[index] = true;
        }
    }
    let mut moved: Vec<usize> = (0..posted.len()).filter(|&index| !matched[index]).collect();
    moved.sort_by_key(|&index| std::cmp::Reverse(posted[index]));
    for index in moved {
        let earlier = free
            .iter()
            .enumerate()
            .filter(|&(_, open)| *open < posted[index])
            .max_by_key(|&(_, open)| *open)
            .map(|(at, _)| at);
        if let Some(at) = earlier {
            free.swap_remove(at);
            matched[index] = true;
        }
    }
    matched
}

/// The open waits of `session`, by agent: their starts.
fn open_by_agent(session: &SessionSummary) -> HashMap<Agent, Vec<Timestamp>> {
    let mut open: HashMap<Agent, Vec<Timestamp>> = HashMap::new();
    for attention in open_waits(session) {
        open.entry(attention.agent_id.clone())
            .or_default()
            .push(attention.since);
    }
    open
}

/// The rules' state.
#[derive(Debug)]
pub struct Rules {
    /// When Nakama started: older waits are not announced. Raised when marks are trimmed.
    started: Timestamp,
    /// Per session and agent, the newest `since` announced or passed over.
    announced: HashMap<Mark, Timestamp>,
    /// Per session and agent, the notifications on screen. Usually one; an agent's older wait can
    /// stay open beside a newer one until something closes it.
    posted: HashMap<SessionKey, HashMap<Agent, Vec<Posted>>>,
    /// Until the startup listing came in: the sessions change events reported, with their open
    /// waits, which are newer than the listing's. `None` once it came.
    reported: Option<HashMap<SessionKey, HashMap<Agent, Vec<Timestamp>>>>,
}

impl Rules {
    /// Rules for an app that started at `started`.
    #[must_use]
    pub fn new(started: Timestamp) -> Self {
        Self {
            started,
            announced: HashMap::new(),
            posted: HashMap::new(),
            reported: Some(HashMap::new()),
        }
    }

    /// What to do after a change event, with the window `focused` or not.
    pub fn changed(&mut self, changed: &SessionsChanged, focused: bool) -> Vec<Action> {
        let mut withdraw = Vec::new();
        let mut actions = Vec::new();
        for session in &changed.sessions {
            let open = open_by_agent(session);
            withdraw.extend(self.withdraw_closed(&session.key, &open));
            self.report(&session.key, open);
            // Oldest first: an agent's two waits in one change both post.
            let mut waits: Vec<&Attention> = open_waits(session).iter().collect();
            waits.sort_by_key(|attention| attention.since);
            for attention in waits {
                if self.announce(&session.key, attention) && !focused {
                    let notice = notice(session, attention);
                    self.posted
                        .entry(session.key.clone())
                        .or_default()
                        .entry(attention.agent_id.clone())
                        .or_default()
                        .push(Posted {
                            id: notice.id.clone(),
                            since: attention.since,
                        });
                    actions.push(Action::Post(notice));
                }
            }
        }
        for key in &changed.hidden {
            withdraw.extend(self.withdraw_closed(key, &HashMap::new()));
            self.report(key, HashMap::new());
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
        let mut withdraw = Vec::new();
        for key in keys {
            withdraw.extend(self.withdraw_closed(key, &HashMap::new()));
            self.report(key, HashMap::new());
        }
        if withdraw.is_empty() {
            return Vec::new();
        }
        withdraw.sort();
        vec![Action::Withdraw(withdraw)]
    }

    /// Takes the startup listing and the notifications Notification Center still holds from an
    /// earlier run (`delivered`, by request identifier). Those whose wait is still open are kept,
    /// and withdrawn once it closes; the rest are withdrawn now. A session a change event already
    /// reported is judged by that event, which is newer than the listing. A wait this run posted
    /// for is its own: an older notification cannot claim it. Nothing is announced here: waits
    /// that started before Nakama did never are, and newer ones come in change events.
    pub fn restored(&mut self, sessions: &[SessionSummary], delivered: &[String]) -> Vec<Action> {
        let mut open = self.reported.take().unwrap_or_default();
        for session in sessions {
            if !open.contains_key(&session.key) {
                open.insert(session.key.clone(), open_by_agent(session));
            }
        }
        let ours: HashSet<&String> = self
            .posted
            .values()
            .flat_map(HashMap::values)
            .flatten()
            .map(|posted| &posted.id)
            .collect();
        let mut left: HashMap<Mark, Vec<Posted>> = HashMap::new();
        let mut withdraw = Vec::new();
        for id in delivered.iter().filter(|id| !ours.contains(id)) {
            match parse_wait_id(id) {
                Some((key, agent, since)) => left.entry((key, agent)).or_default().push(Posted {
                    id: id.clone(),
                    since,
                }),
                None => withdraw.push(id.clone()),
            }
        }
        for ((key, agent), earlier) in left {
            let posted = self
                .posted
                .get(&key)
                .and_then(|posted| posted.get(&agent))
                .map_or(&[][..], Vec::as_slice);
            let starts: Vec<Timestamp> = posted
                .iter()
                .chain(&earlier)
                .map(|posted| posted.since)
                .collect();
            let waits = open
                .get(&key)
                .and_then(|open| open.get(&agent))
                .map_or(&[][..], Vec::as_slice);
            let matched = still_open(&starts, waits);
            let mut kept = Vec::new();
            for (posted, open) in earlier.into_iter().zip(&matched[posted.len()..]) {
                if *open {
                    kept.push(posted);
                } else {
                    withdraw.push(posted.id);
                }
            }
            if !kept.is_empty() {
                self.posted
                    .entry(key)
                    .or_default()
                    .entry(agent)
                    .or_default()
                    .extend(kept);
            }
        }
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

    /// Records `attention` as seen. The mark never moves earlier: a wait whose start moved
    /// earlier and back is still the one announced.
    fn mark(&mut self, key: &SessionKey, attention: &Attention) {
        let mark = self
            .announced
            .entry((key.clone(), attention.agent_id.clone()))
            .or_insert(attention.since);
        *mark = (*mark).max(attention.since);
    }

    /// Records the session's open waits for the startup listing, until it came.
    fn report(&mut self, key: &SessionKey, open: HashMap<Agent, Vec<Timestamp>>) {
        if let Some(reported) = &mut self.reported {
            reported.insert(key.clone(), open);
        }
    }

    /// Takes the session's notifications whose wait is not among the `open` ones off the posted
    /// list, and returns their request identifiers.
    fn withdraw_closed(
        &mut self,
        key: &SessionKey,
        open: &HashMap<Agent, Vec<Timestamp>>,
    ) -> Vec<String> {
        let Some(posted) = self.posted.get_mut(key) else {
            return Vec::new();
        };
        let mut closed = Vec::new();
        for (agent, notices) in posted.iter_mut() {
            let starts: Vec<Timestamp> = notices.iter().map(|posted| posted.since).collect();
            let waits = open.get(agent).map_or(&[][..], Vec::as_slice);
            let matched = still_open(&starts, waits);
            let mut index = 0;
            notices.retain(|posted| {
                let keep = matched[index];
                index += 1;
                if !keep {
                    closed.push(posted.id.clone());
                }
                keep
            });
        }
        posted.retain(|_, notices| !notices.is_empty());
        if posted.is_empty() {
            self.posted.remove(key);
        }
        closed
    }

    /// Keeps the marks bounded: past [`MAX_MARKS`], the newest half by `since` stays, and waits
    /// older than those kept are no longer announced, so a wait whose mark went is not announced
    /// again.
    fn trim(&mut self) {
        if self.announced.len() <= MAX_MARKS {
            return;
        }
        let mut since: Vec<Timestamp> = self.announced.values().copied().collect();
        since.sort_unstable();
        let keep_from = since[since.len() - MAX_MARKS / 2];
        self.announced
            .retain(|_, &mut announced| announced >= keep_from);
        self.started = self.started.max(keep_from);
    }

    /// How many marks are kept.
    #[cfg(test)]
    pub fn marks(&self) -> usize {
        self.announced.len()
    }
}

/// The zero-width joiner, which joins the characters around it into one emoji.
const ZWJ: char = '\u{200D}';

/// Whether `c` belongs to the character before it: a combining mark, a variation selector, an
/// emoji modifier or tag, or a zero-width joiner. An approximation of Unicode's grapheme rules
/// for the scripts and emoji a notification is likely to hold, without a segmentation crate.
fn extends(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{0483}'..='\u{0489}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0900}'..='\u{0903}'
            | '\u{093A}'..='\u{094F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | ZWJ
            | '\u{20D0}'..='\u{20FF}'
            | '\u{3099}'..='\u{309A}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{E0020}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// Whether `c` is a regional indicator, two of which make a flag.
fn regional(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

/// Cuts `text` to `max` characters, ending with `…` when it was longer, after folding every run of
/// whitespace (line breaks included) into one space. The cut never splits an accented letter, an
/// emoji sequence or a flag: it moves back to the start of one.
fn clip(text: &str, max: usize) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = folded.chars().collect();
    if chars.len() <= max {
        return folded;
    }
    let mut cut = max.saturating_sub(1);
    while cut > 0 && (extends(chars[cut]) || chars[cut - 1] == ZWJ) {
        cut -= 1;
    }
    let flags = chars[..cut]
        .iter()
        .rev()
        .take_while(|&&c| regional(c))
        .count();
    if flags % 2 == 1 {
        cut -= 1;
    }
    let mut clipped: String = chars[..cut].iter().collect();
    clipped.truncate(clipped.trim_end().len());
    clipped.push('…');
    clipped
}

/// Text that is not blank, trimmed.
fn present(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

/// The project folder's name, as Home's card shows it: the last part of the first usable folder
/// of the resolved project, the project folder, and the folder the session started in.
fn project_name(session: &SessionSummary) -> Option<String> {
    [
        session
            .project
            .as_ref()
            .map(|project| project.path.as_str()),
        session.project_dir.as_deref(),
        session.start_cwd.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|path| {
        let name = std::path::Path::new(path.trim()).file_name()?.to_str()?;
        present(Some(name)).map(str::to_owned)
    })
}

/// What a held peer message's notification says (Q86, PRD 09 FR-16).
pub const HELD_MESSAGE_ASK: &str =
    "A message from another session needs your approval in the session";

/// What the session asks (Q55's proposal).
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
        // Q86: approved in the session itself, never from Nakama.
        AttentionRequest::HeldMessage { .. } => HELD_MESSAGE_ASK.to_owned(),
    };
    let text = match attention.agent_id {
        Some(_) => format!("Sub-agent · {text}"),
        None => text,
    };
    clip(&text, MAX_BODY)
}

/// The notification for one wait of `session` (Q55's proposal): the session's title, else its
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
