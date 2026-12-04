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
//! # The sink
//!
//! [`Transcripts`] calls its sink from each open conversation's thread, and a close (or a new
//! open of the same number) waits for a call under way. So the sink only pushes the event onto an
//! unbounded queue, which never waits, and one thread of its own emits the queue to the webview.
//! A command therefore never waits on the webview, and a slow webview delays neither another
//! conversation's reading nor any open or close: only the queue grows.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use nakama_core::transcript::{
    Command, ConversationId, Event, EventBody, SentMessages, TranscriptSource, Transcripts,
};
use nakama_schema::SessionKey;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event as _;

use crate::sessions::{SessionReader, SessionsError};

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
        }
    }

    /// The app's own: each change is emitted to the webview, and inbox prompts are marked "Sent
    /// from Nakama" when `sent` recorded them (RPL-4).
    pub fn for_this_app<R: Runtime>(app: &AppHandle<R>, sent: Arc<dyn SentMessages>) -> Self {
        let app = app.clone();
        Self::with(
            move |sink| Transcripts::new(sink).with_sent_messages(sent),
            move |changed| {
                if let Err(error) = changed.emit(&app) {
                    tracing::warn!(%error, "could not send conversation_changed to the webview");
                }
            },
        )
    }

    fn open(&self, conversation: ConversationNumber, source: TranscriptSource) {
        self.transcripts.handle(Command::Open {
            conversation: ConversationId::from(conversation),
            source,
        });
    }

    fn close(&self, conversation: ConversationNumber) {
        self.transcripts.handle(Command::Close {
            conversation: ConversationId::from(conversation),
        });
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
/// no transcript path to read.
#[tauri::command]
#[specta::specta]
pub async fn open_conversation(
    reader: State<'_, SessionReader>,
    conversations: State<'_, Conversations>,
    conversation: ConversationNumber,
    key: SessionKey,
    agent_id: Option<String>,
) -> Result<(), OpenConversationError> {
    let session = reader
        .get(key)
        .await?
        .ok_or(OpenConversationError::NoSession)?;
    let path = session
        .transcript_path
        .as_deref()
        .and_then(transcript_path)
        .ok_or(OpenConversationError::NoTranscript)?;
    let source = match agent_id {
        None => TranscriptSource::Session { path },
        Some(agent_id) => TranscriptSource::Subagent {
            session_transcript: path,
            agent_id,
        },
    };
    // An open waits only for a closing conversation's push onto the queue (module docs).
    conversations.open(conversation, source);
    Ok(())
}

/// Stops reading `conversation`. Events of it already queued may still arrive: keep only those
/// of the conversation you have open. Closing a number not open does nothing.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn close_conversation(
    conversations: State<'_, Conversations>,
    conversation: ConversationNumber,
) {
    conversations.close(conversation);
}

#[cfg(test)]
mod tests;
