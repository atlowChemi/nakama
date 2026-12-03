//! The UI's command and event stream: open a conversation, get its items, then every change while
//! it stays open (PRD 08 FR-3, FR-6).
//!
//! [`Conversation`] reads one transcript ([`Tail`]) through a [`Parser`]; each
//! [`Conversation::poll`] returns what changed as [`EventBody`]s. [`Transcripts`] runs one
//! conversation per [`Command::Open`] on its own thread, polling every
//! [`DEFAULT_POLL_INTERVAL`], until [`Command::Close`]. Nothing is written anywhere: the items live
//! in the parser while the conversation is open and in the events handed to the sink.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::item::{ConversationMeta, Item, ParseStats, ResponseUsage};
use super::parse::{Parser, SentMessages, TranscriptKind};
use super::subagent::subagent_transcript;
use super::tail::{Chunk, Progress, Tail, Unavailable};

/// How often an open transcript is checked for new lines: well inside PRD 08 AC-2's second.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// The most items one [`EventBody::Items`] carries; a long transcript loads in several.
pub const ITEMS_PER_EVENT: usize = 500;

/// The UI's name for one open conversation.
pub type ConversationId = u64;

/// Which transcript to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TranscriptSource {
    /// A session's transcript, at its `transcript_path`.
    Session {
        /// The transcript's path.
        path: PathBuf,
    },
    /// A sub-agent's own transcript, beside its session's.
    Subagent {
        /// The session's transcript path.
        session_transcript: PathBuf,
        /// The sub-agent's id ([`super::SubagentLaunch::agent_id`]).
        agent_id: String,
    },
}

impl TranscriptSource {
    fn resolve(&self) -> Option<(PathBuf, TranscriptKind)> {
        match self {
            Self::Session { path } => Some((path.clone(), TranscriptKind::Session)),
            Self::Subagent {
                session_transcript,
                agent_id,
            } => subagent_transcript(session_transcript, agent_id)
                .map(|path| (path, TranscriptKind::Subagent)),
        }
    }
}

/// What the UI asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Start reading a transcript, replacing whatever `conversation` read before.
    Open {
        /// The UI's name for it, which every event about it carries.
        conversation: ConversationId,
        /// What to read.
        source: TranscriptSource,
    },
    /// Stop reading it. No event about it follows.
    Close {
        /// The conversation to close.
        conversation: ConversationId,
    },
}

/// One change to an open conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    /// The conversation it is about.
    pub conversation: ConversationId,
    /// What changed.
    #[serde(flatten)]
    pub body: EventBody,
}

/// What changed in a conversation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EventBody {
    /// Forget every item, the conversation's facts and every usage record: what follows is the
    /// whole conversation again. Every open starts with one (so a reused [`ConversationId`] starts
    /// clean), and one follows when the transcript is replaced or rewritten. A [`Self::Meta`]
    /// always follows a reset, and usage is reported again, so USG-5 must drop what it counted
    /// for the conversation before.
    Reset,
    /// Items added or changed.
    Items {
        /// New items, after every item before them.
        appended: Vec<Item>,
        /// Items sent before that changed, each whole, to replace by [`Item::id`].
        updated: Vec<Item>,
        /// Responses whose usage is new, each once.
        usage: Vec<ResponseUsage>,
        /// What was read so far.
        stats: ParseStats,
    },
    /// The conversation's facts changed.
    Meta {
        /// The facts now.
        meta: ConversationMeta,
    },
    /// Every line written so far has been read: the first read is complete. A long transcript is
    /// read over several polls, each sending its items, before this. Sent again when the read
    /// after each [`Self::Reset`] is complete.
    Loaded {
        /// What was read.
        stats: ParseStats,
    },
    /// The transcript cannot be read (PRD 08 FR-8). Items already sent still hold; reading
    /// resumes when the file is back.
    Unavailable {
        /// Why.
        reason: Unavailable,
    },
}

/// One open transcript, read on demand.
pub struct Conversation {
    tail: Option<Tail>,
    kind: TranscriptKind,
    sent: Option<Arc<dyn SentMessages>>,
    parser: Parser,
    loaded: bool,
    unavailable: Option<Unavailable>,
    /// No poll yet: the next one starts with a reset.
    fresh: bool,
    /// The last poll stopped before the end of what is written.
    more: bool,
}

impl fmt::Debug for Conversation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Conversation")
            .field("tail", &self.tail)
            .field("parser", &self.parser)
            .field("loaded", &self.loaded)
            .finish_non_exhaustive()
    }
}

impl Conversation {
    /// Opens `source`. Nothing is read until [`Self::poll`].
    #[must_use]
    pub fn open(source: &TranscriptSource, sent: Option<Arc<dyn SentMessages>>) -> Self {
        let (tail, kind) = match source.resolve() {
            Some((path, kind)) => (Some(Tail::new(path)), kind),
            None => (None, TranscriptKind::Subagent),
        };
        Self {
            tail,
            kind,
            parser: new_parser(kind, sent.as_ref()),
            sent,
            loaded: false,
            unavailable: None,
            fresh: true,
            more: false,
        }
    }

    /// Whether the last poll stopped before the end of what is written: poll again soon.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.more
    }

    /// The items read so far.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        self.parser.items()
    }

    /// Reads what was written since the last poll and says what changed.
    pub fn poll(&mut self) -> Vec<EventBody> {
        let mut events = Vec::new();
        let mut reset = std::mem::take(&mut self.fresh);
        if reset {
            events.push(EventBody::Reset);
        }
        let Some(tail) = &mut self.tail else {
            if reset {
                events.push(EventBody::Meta {
                    meta: self.parser.meta().clone(),
                });
            }
            self.mark_unavailable(Unavailable::Missing, &mut events);
            return events;
        };
        let (kind, sent) = (self.kind, &self.sent);
        let parser = &mut self.parser;
        let read = tail.read(|chunk| match chunk {
            Chunk::Reset => {
                *parser = new_parser(kind, sent.as_ref());
                reset = true;
                events.push(EventBody::Reset);
            }
            // A fragment a crashed writer left, joined to the next line, is the parser's to undo.
            Chunk::Line(line) | Chunk::Rejoined { line, .. } => {
                parser.push_line(line);
            }
            Chunk::Oversized => parser.push_oversized(),
        });
        let changes = self.parser.take_changes();
        let stats = self.parser.stats().clone();
        let mut appended = changes.appended;
        let (mut updated, mut usage) = (changes.updated, changes.usage);
        while !appended.is_empty() || !updated.is_empty() || !usage.is_empty() {
            let later = appended.split_off(appended.len().min(ITEMS_PER_EVENT));
            events.push(EventBody::Items {
                appended: std::mem::replace(&mut appended, later),
                updated: std::mem::take(&mut updated),
                usage: std::mem::take(&mut usage),
                stats: stats.clone(),
            });
        }
        let meta = changes
            .meta
            .or_else(|| reset.then(|| self.parser.meta().clone()));
        if let Some(meta) = meta {
            events.push(EventBody::Meta { meta });
        }
        if reset {
            // What follows a reset is a whole first read again, which ends in `Loaded`.
            self.loaded = false;
        }
        self.more = matches!(read, Ok(Progress::More));
        match read {
            Ok(Progress::More) => self.unavailable = None,
            Ok(Progress::Done) => {
                self.unavailable = None;
                if !self.loaded {
                    self.loaded = true;
                    events.push(EventBody::Loaded { stats });
                }
            }
            Err(reason) => self.mark_unavailable(reason, &mut events),
        }
        events
    }

    fn mark_unavailable(&mut self, reason: Unavailable, events: &mut Vec<EventBody>) {
        if self.unavailable != Some(reason) {
            self.unavailable = Some(reason);
            events.push(EventBody::Unavailable { reason });
        }
    }
}

fn new_parser(kind: TranscriptKind, sent: Option<&Arc<dyn SentMessages>>) -> Parser {
    let parser = Parser::new(kind);
    match sent {
        Some(sent) => parser.with_sent_messages(Arc::clone(sent)),
        None => parser,
    }
}

/// Where events go: the app forwards them to the UI.
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

/// Runs the conversations the UI has open.
///
/// The sink is called from the conversations' threads, one conversation's events in order. Once
/// [`Command::Close`] (or a new [`Command::Open`] of the same conversation) returns, no event of
/// what it closed is sent: closing waits for a send under way. So the sink must not call back
/// into this [`Transcripts`], nor wait on a lock or a bounded channel that a caller of
/// [`Self::handle`] (or the one dropping it) holds or drains. A slow sink also delays every
/// [`Self::handle`] and drop, which wait for each other. [`Self::handle`] may be called from
/// several threads at once.
pub struct Transcripts {
    sink: Sink,
    sent: Option<Arc<dyn SentMessages>>,
    interval: Duration,
    open: Mutex<HashMap<ConversationId, Watch>>,
}

impl fmt::Debug for Transcripts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transcripts")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// One conversation's thread: dropping `stop` ends it. The thread sends events only while it
/// holds `closed` and finds it false, so closing waits for a send under way.
struct Watch {
    stop: mpsc::Sender<()>,
    closed: Arc<Mutex<bool>>,
}

impl Watch {
    fn close(self) {
        *lock(&self.closed) = true;
        drop(self.stop);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Transcripts {
    /// Sends every event to `sink`, from the conversations' threads.
    #[must_use]
    pub fn new(sink: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            sink: Arc::new(sink),
            sent: None,
            interval: DEFAULT_POLL_INTERVAL,
            open: Mutex::new(HashMap::new()),
        }
    }

    /// Checks open transcripts every `interval` instead of [`DEFAULT_POLL_INTERVAL`].
    #[must_use]
    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }

    /// Asks `sent` whether each inbox prompt is one Nakama sent (RPL-4).
    #[must_use]
    pub fn with_sent_messages(mut self, sent: Arc<dyn SentMessages>) -> Self {
        self.sent = Some(sent);
        self
    }

    /// Carries out `command`.
    pub fn handle(&self, command: Command) {
        match command {
            Command::Open {
                conversation,
                source,
            } => self.open(conversation, &source),
            Command::Close { conversation } => self.close(conversation),
        }
    }

    /// Closes what the conversation had open and starts reading `source`, all under the lock of
    /// the open conversations, so two opens or an open and a close of one conversation never
    /// interleave.
    fn open(&self, conversation: ConversationId, source: &TranscriptSource) {
        let reader = Conversation::open(source, self.sent.clone());
        let mut watches = self.watches();
        if let Some(watch) = watches.remove(&conversation) {
            watch.close();
        }
        match self.spawn(conversation, reader) {
            Some(watch) => {
                if let Some(watch) = watches.insert(conversation, watch) {
                    watch.close();
                }
            }
            None => {
                for body in [
                    EventBody::Reset,
                    EventBody::Meta {
                        meta: ConversationMeta::default(),
                    },
                    EventBody::Unavailable {
                        reason: Unavailable::Unreadable,
                    },
                ] {
                    (self.sink)(Event { conversation, body });
                }
            }
        }
    }

    /// Starts the thread that polls `reader`; `None` when no thread could be started.
    fn spawn(&self, conversation: ConversationId, mut reader: Conversation) -> Option<Watch> {
        let (stop, stopped) = mpsc::channel::<()>();
        let closed = Arc::new(Mutex::new(false));
        let sink = Arc::clone(&self.sink);
        let interval = self.interval;
        let flag = Arc::clone(&closed);
        let spawned = thread::Builder::new()
            .name("nakama-transcript".to_owned())
            .spawn(move || {
                loop {
                    let events = reader.poll();
                    {
                        let closed = lock(&flag);
                        if *closed {
                            return;
                        }
                        for body in events {
                            sink(Event { conversation, body });
                        }
                    }
                    if reader.has_more() {
                        match stopped.try_recv() {
                            Err(TryRecvError::Empty) => continue,
                            Ok(()) | Err(TryRecvError::Disconnected) => return,
                        }
                    }
                    match stopped.recv_timeout(interval) {
                        Err(RecvTimeoutError::Timeout) => {}
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            });
        spawned.ok().map(|_| Watch { stop, closed })
    }

    fn close(&self, conversation: ConversationId) {
        if let Some(watch) = self.watches().remove(&conversation) {
            watch.close();
        }
    }

    fn watches(&self) -> MutexGuard<'_, HashMap<ConversationId, Watch>> {
        lock(&self.open)
    }
}

impl Drop for Transcripts {
    fn drop(&mut self) {
        for (_, watch) in self.watches().drain() {
            watch.close();
        }
    }
}
