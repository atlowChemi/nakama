//! Answering requests (PRD 02 FR-9, spec question Q2).
//!
//! A batch may carry a [`Request`]. Once its messages are committed, the connection asks the
//! server's [`Responder`] for the answer and writes it back as exactly one response line
//! ([`nakama_schema::framing::write_response`]). While it waits, it watches the connection: when
//! the producer closes it, or the request's own timeout ([`Request::timeout_ms`]) passes, the
//! responder's future is dropped unanswered and nothing is written.
//!
//! Until a responder is set ([`super::IngestServer::with_responder`]), every request is answered
//! at once with a `rejected` response ([`Unsupported`]), so no producer waits for an answer that
//! cannot come.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use nakama_schema::{Message, RejectReason, Rejection, Request, ResponseBody};

/// The answer a [`Responder`] gives, when it is ready.
pub type ResponseFuture = Pin<Box<dyn Future<Output = ResponseBody> + Send>>;

/// Answers the requests producers send (permission decisions, PRD 09; MCP relays, PRD 12).
///
/// Implemented for any `Fn(Request, Vec<Message>) -> ResponseFuture` that is `Send + Sync`.
pub trait Responder: Send + Sync {
    /// Answers `request`. `messages` are the messages of the request's batch, already committed
    /// to the store (an ignored session's events are dropped there, but still passed here).
    ///
    /// The future is dropped unanswered when the producer closes the connection first, or when
    /// the request's [`timeout_ms`](Request::timeout_ms) passes; dropping it is the signal that the
    /// producer has stopped waiting. [`Responder::unanswered`] then says which.
    fn respond(&self, request: Request, messages: Vec<Message>) -> ResponseFuture;

    /// Says why the future [`Responder::respond`] gave for `request` was dropped unanswered,
    /// right after it was dropped. Not called when the server stops with requests still waiting.
    /// Does nothing unless a responder needs to know.
    fn unanswered(&self, request: &Request, why: Unanswered) {
        let _ = (request, why);
    }
}

/// Why a request was dropped unanswered ([`Responder::unanswered`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// The producer closed the connection: it stopped waiting.
    HungUp,
    /// The request's [`timeout_ms`](Request::timeout_ms) passed (or the server's ceiling).
    TimedOut,
    /// The producer sent more on the connection before the answer, so the request was rejected.
    Pipelined,
}

impl<F> Responder for F
where
    F: Fn(Request, Vec<Message>) -> ResponseFuture + Send + Sync,
{
    fn respond(&self, request: Request, messages: Vec<Message>) -> ResponseFuture {
        self(request, messages)
    }
}

/// Rejects every request as [`RejectReason::Unsupported`], at once: the responder of a server that
/// was given none.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unsupported;

impl Responder for Unsupported {
    fn respond(&self, request: Request, _messages: Vec<Message>) -> ResponseFuture {
        let body = rejected(
            RejectReason::Unsupported,
            &format!(
                "this app does not answer `{}` requests",
                request.body.kind()
            ),
        );
        Box::pin(std::future::ready(body))
    }
}

/// A `rejected` body for `reason`, its message cut to
/// [`nakama_schema::limits::REJECTION_MESSAGE_CHARS`].
pub(super) fn rejected(reason: RejectReason, message: &str) -> ResponseBody {
    ResponseBody::Rejected(Rejection {
        reason,
        message: nakama_schema::limits::truncate_chars(
            message,
            nakama_schema::limits::REJECTION_MESSAGE_CHARS,
        ),
    })
}

/// How the server answers requests: its responder, shared by its connections, and the longest a
/// request may wait for it.
#[derive(Clone)]
pub(super) struct Requests {
    /// Who answers.
    pub(super) responder: Arc<dyn Responder>,
    /// [`super::IngestConfig::max_request_wait`].
    pub(super) max_wait: Duration,
}

impl Requests {
    /// No responder yet ([`Unsupported`]); requests wait at most `max_wait`.
    pub(super) fn new(max_wait: Duration) -> Self {
        Self {
            responder: Arc::new(Unsupported),
            max_wait,
        }
    }
}

impl fmt::Debug for Requests {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Requests")
            .field("max_wait", &self.max_wait)
            .finish_non_exhaustive()
    }
}
