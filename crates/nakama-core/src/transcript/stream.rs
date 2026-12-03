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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::item::{ConversationMeta, Item, ParseStats, ResponseUsage};
use super::parse::{Parser, SentMessages, TranscriptKind};
use super::subagent::subagent_transcript;
use super::tail::{Chunk, Tail, Unavailable};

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
    /// Forget every item: the transcript was replaced or rewritten, and its items follow again.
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
    /// Every line written so far has been read: the first read is complete.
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
        }
    }

    /// The items read so far.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        self.parser.items()
    }

    /// Reads what was written since the last poll and says what changed.
    pub fn poll(&mut self) -> Vec<EventBody> {
        let mut events = Vec::new();
        let Some(tail) = &mut self.tail else {
            self.mark_unavailable(Unavailable::Missing, &mut events);
            return events;
        };
        let mut reset = false;
        let (kind, sent) = (self.kind, &self.sent);
        let parser = &mut self.parser;
        let read = tail.read(|chunk| match chunk {
            Chunk::Reset => {
                *parser = new_parser(kind, sent.as_ref());
                reset = true;
            }
            Chunk::Line(line) => parser.push_line(line),
        });
        if reset {
            events.push(EventBody::Reset);
        }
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
        if let Some(meta) = changes.meta {
            events.push(EventBody::Meta { meta });
        }
        match read {
            Ok(()) => {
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

/// One conversation's thread: dropping `stop` ends it.
struct Watch {
    stop: mpsc::Sender<()>,
    closed: Arc<AtomicBool>,
}

impl Watch {
    fn close(self) {
        self.closed.store(true, Ordering::SeqCst);
        drop(self.stop);
    }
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

    fn open(&self, conversation: ConversationId, source: &TranscriptSource) {
        self.close(conversation);
        let (stop, stopped) = mpsc::channel::<()>();
        let closed = Arc::new(AtomicBool::new(false));
        let sink = Arc::clone(&self.sink);
        let interval = self.interval;
        let mut reader = Conversation::open(source, self.sent.clone());
        let flag = Arc::clone(&closed);
        let spawned = thread::Builder::new()
            .name("nakama-transcript".to_owned())
            .spawn(move || {
                loop {
                    for body in reader.poll() {
                        if flag.load(Ordering::SeqCst) {
                            return;
                        }
                        sink(Event { conversation, body });
                    }
                    match stopped.recv_timeout(interval) {
                        Err(RecvTimeoutError::Timeout) => {}
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            });
        if spawned.is_err() {
            (self.sink)(Event {
                conversation,
                body: EventBody::Unavailable {
                    reason: Unavailable::Unreadable,
                },
            });
            return;
        }
        self.watches().insert(conversation, Watch { stop, closed });
    }

    fn close(&self, conversation: ConversationId) {
        if let Some(watch) = self.watches().remove(&conversation) {
            watch.close();
        }
    }

    fn watches(&self) -> std::sync::MutexGuard<'_, HashMap<ConversationId, Watch>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Transcripts {
    fn drop(&mut self) {
        for (_, watch) in self.watches().drain() {
            watch.close();
        }
    }
}
