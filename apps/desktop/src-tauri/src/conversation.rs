//! Conversations for the webview (CNV-3, PRD 08 FR-3, FR-6 and FR-8): open a session's
//! transcript, receive its items as [`ConversationChanged`] events while it stays open, and close
//! it.
//!
//! The webview names a session, and a sub-agent of it, never a path. The command looks the
//! session up through the [`SessionReader`] (so an ignored session has none) and reads the
//! transcript its events reported, only when that is an absolute path to a `.jsonl` file with no
//! `..` in it. Reading is [`Transcripts`]': nothing from the transcript is written anywhere (FR-3,
//! AC-6), and a missing file is reported as an event and read once it is back.
//!
//! The webview picks the conversation's number, a new one for each open, and keeps only the
//! events of the number it has open. Events of a conversation it just closed may still arrive
//! after `close_conversation` returns, because they leave through a queue (below).
//!
//! An item carries where each image is, never its data: `conversation_image` reads one image when
//! the view shows it (CNV-8), from the same transcript, found the same way.
//!
//! Only the main window reads conversations: its commands are refused from any other webview,
//! and the events go to it alone. A page that loads in it (a reload) closes every conversation,
//! so none goes on being read for a page that is gone.
//!
//! # An open and a close at once
//!
//! `open_conversation` looks the session up before it opens anything, and a close can arrive
//! meanwhile. So each open takes a ticket for its number first, and a close of the number takes
//! it back: an open whose ticket is gone, or was replaced by a later open of the number, opens
//! nothing. The ticket is checked and the conversation opened under one lock, which a close
//! takes too, so no close falls between them.
//!
//! # The sink
//!
//! [`Transcripts`] calls its sink from each open conversation's thread, and a close (or a new
//! open of the same number) waits for a call under way. So the sink only pushes the event onto an
//! unbounded queue, which never waits, and one thread of its own emits the queue to the webview.
//! A command therefore never waits on the webview, and a slow webview delays neither another
//! conversation's reading nor any open or close: only the queue grows.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use nakama_core::transcript::{
    Command, ConversationId, Event, EventBody, ImageAt, ImageData, ImageError, SentMessages,
    TranscriptSource, Transcripts, read_image,
};
use nakama_schema::SessionKey;
use serde::Serialize;
use specta::Type;
use tauri::webview::{PageLoadEvent, PageLoadPayload};
use tauri::{AppHandle, Manager, Runtime, State, Webview, async_runtime};
use tauri_specta::Event as _;
use tokio::sync::Semaphore;

use crate::sessions::{SessionReader, SessionsError};
use crate::window;

/// The webview's number for one open conversation. A `u32`, which TypeScript reads as a
/// `number`; `nakama-core` keeps it as a [`ConversationId`].
pub type ConversationNumber = u32;

/// One change to an open conversation: what [`EventBody`] says, about `conversation`.
///
/// Every open starts with a `reset`, then the items in order (`items`, at most 500 a time),
/// `meta`, and `loaded` once everything written so far has been read; `unavailable` when the
/// transcript cannot be read. See `nakama_core::transcript` for each.
#[derive(Debug, Clone, PartialEq, Serialize, Type, tauri_specta::Event)]
pub struct ConversationChanged {
    /// The conversation it is about, as `open_conversation` named it.
    pub conversation: ConversationNumber,
    /// What changed.
    pub change: EventBody,
}

impl ConversationChanged {
    fn from_event(event: Event) -> Option<Self> {
        Some(Self {
            conversation: ConversationNumber::try_from(event.conversation).ok()?,
            change: event.body,
        })
    }
}

/// The open conversations. Kept in Tauri's state.
pub struct Conversations {
    transcripts: Transcripts,
    numbers: Mutex<Numbers>,
}

/// Which numbers are open, and which are being opened (module docs).
#[derive(Debug, Default)]
struct Numbers {
    /// The numbers [`Transcripts`] reads.
    open: HashSet<ConversationNumber>,
    /// The ticket of the last open under way for each number.
    opening: HashMap<ConversationNumber, u64>,
    /// The last ticket handed out.
    last_ticket: u64,
}

/// An open under way: [`Conversations::begin`] hands it out before the session is looked up.
#[derive(Debug)]
pub(crate) struct Opening {
    conversation: ConversationNumber,
    ticket: u64,
}

impl std::fmt::Debug for Conversations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conversations").finish_non_exhaustive()
    }
}

impl Conversations {
    /// Sends every change to `emit`, from a thread of its own (module docs), with the
    /// [`Transcripts`] that `build` makes from the sink.
    pub(crate) fn with(
        build: impl FnOnce(Box<dyn Fn(Event) + Send + Sync>) -> Transcripts,
        emit: impl Fn(ConversationChanged) + Send + 'static,
    ) -> Self {
        let (queue, queued) = mpsc::channel::<Event>();
        // A `Sender` is `Sync`: conversations' threads push onto the queue at once.
        let sink = move |event: Event| {
            // The queue is only gone when the emitting thread is, and then no one listens.
            let _ = queue.send(event);
        };
        let spawned = thread::Builder::new()
            .name("nakama-conversation-events".to_owned())
            .spawn(move || {
                for event in queued {
                    if let Some(changed) = ConversationChanged::from_event(event) {
                        emit(changed);
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the conversation events thread");
        }
        Self {
            transcripts: build(Box::new(sink)),
            numbers: Mutex::default(),
        }
    }

    /// The app's own: each change is emitted to the webview, and inbox prompts are marked "Sent
    /// from Nakama" when `sent` recorded them (RPL-4).
    pub fn for_this_app<R: Runtime>(app: &AppHandle<R>, sent: Arc<dyn SentMessages>) -> Self {
        let app = app.clone();
        Self::with(
            move |sink| Transcripts::new(sink).with_sent_messages(sent),
            move |changed| {
                if let Err(error) = changed.emit_to(&app, window::MAIN) {
                    tracing::warn!(%error, "could not send conversation_changed to the webview");
                }
            },
        )
    }

    fn numbers(&self) -> MutexGuard<'_, Numbers> {
        // A panic under the lock leaves the sets whole: each change is one insert or remove.
        self.numbers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts an open of `conversation`: a later open or close of the number cancels it.
    pub(crate) fn begin(&self, conversation: ConversationNumber) -> Opening {
        let mut numbers = self.numbers();
        numbers.last_ticket += 1;
        let ticket = numbers.last_ticket;
        numbers.opening.insert(conversation, ticket);
        Opening {
            conversation,
            ticket,
        }
    }

    /// Reads `source` as the conversation `opening` opens, unless a later open or a close of its
    /// number came meanwhile. Returns whether it opened.
    pub(crate) fn open(&self, opening: &Opening, source: TranscriptSource) -> bool {
        let mut numbers = self.numbers();
        if numbers.opening.get(&opening.conversation) != Some(&opening.ticket) {
            return false;
        }
        numbers.opening.remove(&opening.conversation);
        numbers.open.insert(opening.conversation);
        // Under the lock, so a close cannot come between the check and the open. An open waits
        // only for a closing conversation's push onto the queue (module docs).
        self.transcripts.handle(Command::Open {
            conversation: ConversationId::from(opening.conversation),
            source,
        });
        true
    }

    /// Ends `opening` without opening anything: the session could not be read.
    pub(crate) fn abandon(&self, opening: &Opening) {
        let mut numbers = self.numbers();
        if numbers.opening.get(&opening.conversation) == Some(&opening.ticket) {
            numbers.opening.remove(&opening.conversation);
        }
    }

    /// Stops reading `conversation`, and cancels an open of it under way.
    pub(crate) fn close(&self, conversation: ConversationNumber) {
        let mut numbers = self.numbers();
        numbers.opening.remove(&conversation);
        numbers.open.remove(&conversation);
        self.transcripts.handle(Command::Close {
            conversation: ConversationId::from(conversation),
        });
    }

    /// Stops reading every conversation, and cancels every open under way.
    pub fn close_all(&self) {
        let mut numbers = self.numbers();
        numbers.opening.clear();
        for conversation in std::mem::take(&mut numbers.open) {
            self.transcripts.handle(Command::Close {
                conversation: ConversationId::from(conversation),
            });
        }
    }
}

/// A page that starts loading in the main window closes every conversation: the page that
/// opened them is gone (a reload), and the new one opens its own.
pub fn on_page_load<R: Runtime>(webview: &Webview<R>, payload: &PageLoadPayload<'_>) {
    if webview.label() == window::MAIN
        && payload.event() == PageLoadEvent::Started
        && let Some(conversations) = webview.try_state::<Conversations>()
    {
        conversations.close_all();
    }
}

/// Why a conversation could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenConversationError {
    /// The session database could not be opened at startup.
    Unavailable,
    /// Reading the database failed.
    Storage {
        /// What went wrong.
        message: String,
    },
    /// Nakama has no such session (or the ignore list hides it).
    NoSession,
    /// The session's agent reported no transcript file, or not as an absolute `.jsonl` path with
    /// no `..`.
    NoTranscript,
    /// The call came from a webview other than the main window, which alone reads conversations.
    NotMainWindow,
}

impl From<SessionsError> for OpenConversationError {
    fn from(error: SessionsError) -> Self {
        match error {
            SessionsError::Unavailable => Self::Unavailable,
            SessionsError::Storage { message } => Self::Storage { message },
        }
    }
}

/// `reported` as a transcript path: an absolute path to a `.jsonl` file with no `..` in it.
/// Whether a file is there is not checked.
pub(crate) fn transcript_path(reported: &str) -> Option<PathBuf> {
    let path = Path::new(reported);
    let transcript = path.is_absolute()
        && path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        && !path
            .components()
            .any(|component| component == Component::ParentDir);
    transcript.then(|| path.to_path_buf())
}

/// Starts reading the conversation of session `key`, or of its sub-agent `agent_id`, as
/// `conversation`: a `conversation_changed` event follows for each change, starting with a
/// `reset`, until `close_conversation`. Opening a number already open reads the new source
/// instead. A transcript that is missing or unreadable is reported by an `unavailable` event and
/// read once it is back; rejects with an `OpenConversationError` only when there is no session or
/// no transcript path to read, or when the call is not the main window's.
///
/// A `close_conversation` of the number, or another open of it, that arrives before this one
/// has looked the session up wins: this one then opens nothing, and still resolves.
#[tauri::command]
#[specta::specta]
pub async fn open_conversation<R: Runtime>(
    webview: Webview<R>,
    reader: State<'_, SessionReader>,
    conversations: State<'_, Conversations>,
    conversation: ConversationNumber,
    key: SessionKey,
    agent_id: Option<String>,
) -> Result<(), OpenConversationError> {
    if webview.label() != window::MAIN {
        return Err(OpenConversationError::NotMainWindow);
    }
    let opening = conversations.begin(conversation);
    match source_of(&reader, key, agent_id).await {
        Ok(source) => {
            conversations.open(&opening, source);
            Ok(())
        }
        Err(error) => {
            conversations.abandon(&opening);
            Err(error)
        }
    }
}

/// What session `key`'s conversation, or its sub-agent `agent_id`'s, is read from.
async fn source_of(
    reader: &SessionReader,
    key: SessionKey,
    agent_id: Option<String>,
) -> Result<TranscriptSource, OpenConversationError> {
    let session = reader
        .get(key)
        .await?
        .ok_or(OpenConversationError::NoSession)?;
    let path = session
        .transcript_path
        .as_deref()
        .and_then(transcript_path)
        .ok_or(OpenConversationError::NoTranscript)?;
    Ok(match agent_id {
        None => TranscriptSource::Session { path },
        Some(agent_id) => TranscriptSource::Subagent {
            session_transcript: path,
            agent_id,
        },
    })
}

/// Stops reading `conversation`, and cancels an open of it under way. Events of it already
/// queued may still arrive: keep only those of the conversation you have open. Closing a number
/// not open does nothing, and so does a call that is not the main window's. Run off the main
/// thread, like `open_conversation`: a close waits for a call of the sink under way.
#[tauri::command(async)]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their arguments by value"
)]
pub fn close_conversation<R: Runtime>(
    webview: Webview<R>,
    conversations: State<'_, Conversations>,
    conversation: ConversationNumber,
) {
    if webview.label() == window::MAIN {
        conversations.close(conversation);
    }
}

/// Why an image could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConversationImageError {
    /// The session database could not be opened at startup.
    Unavailable,
    /// Reading the database failed.
    Storage {
        /// What went wrong.
        message: String,
    },
    /// Nakama has no such session (or the ignore list hides it).
    NoSession,
    /// The session's agent reported no transcript file it can be read from.
    NoTranscript,
    /// The call came from a webview other than the main window.
    NotMainWindow,
    /// The transcript is missing or cannot be read.
    Unreadable,
    /// There is no image at that place: the transcript changed, or the place names something
    /// else.
    Gone,
    /// The image is there, but is not one the view shows: not a PNG, JPEG, GIF or WebP, not
    /// base64, or larger than `MAX_IMAGE_BYTES`.
    NotShown,
}

impl From<OpenConversationError> for ConversationImageError {
    fn from(error: OpenConversationError) -> Self {
        match error {
            OpenConversationError::Unavailable => Self::Unavailable,
            OpenConversationError::Storage { message } => Self::Storage { message },
            OpenConversationError::NoSession => Self::NoSession,
            OpenConversationError::NoTranscript => Self::NoTranscript,
            OpenConversationError::NotMainWindow => Self::NotMainWindow,
        }
    }
}

impl From<ImageError> for ConversationImageError {
    fn from(error: ImageError) -> Self {
        match error {
            ImageError::Unreadable => Self::Unreadable,
            ImageError::Gone => Self::Gone,
            ImageError::NotShown => Self::NotShown,
        }
    }
}

/// How many images are read at once. A feed that scrolls past many images asks for each; the
/// rest wait their turn, so a burst of reads holds at most this many lines of up to
/// `MAX_LINE_BYTES` in memory, and leaves the blocking pool to other work.
const IMAGE_READS: usize = 2;

static READS: Semaphore = Semaphore::const_new(IMAGE_READS);

/// The data of the image at `at` in the conversation of session `key`, or of its sub-agent
/// `agent_id`: an item's `Image::at`. Only a PNG, JPEG, GIF or WebP of at most `MAX_IMAGE_BYTES`
/// comes back, as base64 for a `data:` URL; anything else at that place is refused. The
/// transcript is found as `open_conversation` finds it, and read only for this call: the image is
/// kept nowhere. At most [`IMAGE_READS`] are read at once; the others wait.
#[tauri::command]
#[specta::specta]
pub async fn conversation_image<R: Runtime>(
    webview: Webview<R>,
    reader: State<'_, SessionReader>,
    key: SessionKey,
    agent_id: Option<String>,
    at: ImageAt,
) -> Result<ImageData, ConversationImageError> {
    if webview.label() != window::MAIN {
        return Err(ConversationImageError::NotMainWindow);
    }
    let source = source_of(&reader, key, agent_id).await?;
    read_limited(&READS, source, at).await
}

/// The image at `at` in `source`, read on the blocking pool once `reads` has a permit.
async fn read_limited(
    reads: &Semaphore,
    source: TranscriptSource,
    at: ImageAt,
) -> Result<ImageData, ConversationImageError> {
    // The semaphore is never closed.
    let _permit = reads
        .acquire()
        .await
        .map_err(|_| ConversationImageError::Unavailable)?;
    async_runtime::spawn_blocking(move || read_image(&source, at))
        .await
        .map_err(|_| ConversationImageError::Unreadable)?
        .map_err(ConversationImageError::from)
}

#[cfg(test)]
mod tests;
