//! Answering a question from Nakama (RPL-5, PRD 09 FR-14 and FR-15).
//!
//! A question that ends the turn (`end_of_turn`, such as Claude Desktop's `wrap_up` buttons) is
//! answered by the user's next message, so a picked option is sent to the session as one: its
//! label, posted to the session's inbox socket through the composer's [`Outbox`] (RPL-4), which
//! records it before posting, so the conversation shows it as "Sent from Nakama". The session
//! takes it as a new prompt, which closes the question.
//!
//! Only a session that still asks is answered: its main agent waits on an end-of-turn question
//! that offers this option, and its process runs as far as Nakama follows it (a PID can be
//! reused, so the post must not reach a process that is gone). Anything else is an
//! [`AnswerError`] and nothing is sent; the UI then says to answer in the session.
//!
//! Each question is answered at most once, whichever window asks: [`Answers`] keeps the waits
//! answered from Nakama, by session and when the wait began, and a second answer to one is
//! [`AnswerError::NotAsking`]. A post that failed before anything was written frees the wait
//! again and the Outbox forgets it; one that timed out or failed while writing may have arrived
//! ([`MessageError::may_have_arrived`]), so it stays answered and recorded. Each
//! answer sent is reported as [`QuestionsAnswered`], so every window says it was sent.
//!
//! A session that skips permission prompts (`bypassPermissions`) holds a message from Nakama
//! until the user approves it in the session, and Claude Desktop lets it expire unseen (spec
//! question Q85), so its questions are answered in the session ([`AnswerError::SkipsPrompts`]).
//!
//! Claude Code's own questions (`AskUserQuestion`) and MCP forms are not answered here: a message
//! would not answer them (FR-15). Their options show with "Answer in the session".

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use nakama_core::replies::message::MessageError;
use nakama_core::replies::outbox::Outbox;
use nakama_schema::{AttentionRequest, QuestionOrigin, SessionKey, Timestamp};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

use crate::messages::Messages;
use crate::sessions::{Inbox, ProcessLiveness, SessionReader, SessionStatus};

/// Why `answer_question` sent nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnswerError {
    /// Sessions are unavailable or could not be read.
    Unavailable,
    /// The session no longer asks a question this option answers: it was answered in the
    /// session, or the session moved on. The card resolves with the session's next change.
    NotAsking,
    /// The session's process is not known to run, so Nakama does not post to it.
    NotLive,
    /// The session skips permission prompts, so it would hold the message (module docs).
    SkipsPrompts,
    /// The session reported no inbox socket Nakama can post to: answer in the session.
    NoSocket,
    /// Posting failed; `message` says why. Nothing was sent.
    Failed {
        /// What went wrong, for the log.
        message: String,
    },
}

/// How many answered waits [`Answers`] remembers; the oldest go first.
pub const ANSWERED_KEPT: usize = 64;

/// A question answered from Nakama.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AnsweredQuestion {
    /// The session that asked.
    pub session: SessionKey,
    /// When the question's wait began, in microseconds since 1970: the attention's `since`.
    pub since: Timestamp,
    /// The option sent.
    pub option: String,
}

/// The waits answered from Nakama, the last [`ANSWERED_KEPT`], oldest first (module docs).
#[derive(Debug, Default)]
pub struct Answers(Mutex<VecDeque<AnsweredQuestion>>);

impl Answers {
    /// Marks `session`'s wait that began at `since` answered with `option`, unless it already
    /// was: then [`AnswerError::NotAsking`].
    fn claim(
        &self,
        session: &SessionKey,
        since: Timestamp,
        option: &str,
    ) -> Result<(), AnswerError> {
        let mut answered = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if answered
            .iter()
            .any(|answer| &answer.session == session && answer.since == since)
        {
            return Err(AnswerError::NotAsking);
        }
        answered.push_back(AnsweredQuestion {
            session: session.clone(),
            since,
            option: option.to_owned(),
        });
        if answered.len() > ANSWERED_KEPT {
            answered.pop_front();
        }
        Ok(())
    }

    /// Frees `session`'s wait that began at `since`: nothing was sent to it.
    fn release(&self, session: &SessionKey, since: Timestamp) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|answer| !(&answer.session == session && answer.since == since));
    }

    /// The waits answered from Nakama, oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<AnsweredQuestion> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }
}

/// A question was answered from Nakama: replace the whole list with `answered`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct QuestionsAnswered {
    /// The questions answered from Nakama, the last [`ANSWERED_KEPT`], oldest first.
    pub answered: Vec<AnsweredQuestion>,
}

/// Answers session `key`'s end-of-turn question, the wait that began at `since`, with the option
/// labelled `option`, by posting
/// that label to the session as a message (module docs). Resolves once the session's inbox took
/// the message, within two seconds; rejects with an `AnswerError` when nothing was sent, when
/// the session no longer waits on that question (it asked another since), or when the question
/// was already answered from Nakama.
#[tauri::command]
#[specta::specta]
pub async fn answer_question<R: Runtime>(
    app: AppHandle<R>,
    reader: State<'_, SessionReader>,
    answers: State<'_, Answers>,
    messages: State<'_, Messages>,
    key: SessionKey,
    since: Timestamp,
    option: String,
) -> Result<(), AnswerError> {
    let inbox = reader
        .inbox(key.clone())
        .await
        .map_err(|_| AnswerError::Unavailable)?
        .ok_or(AnswerError::NotAsking)?;
    let (sent, kept) = send_answer(messages.outbox(), &answers, &inbox, &key, since, &option).await;
    if kept {
        let changed = QuestionsAnswered {
            answered: answers.list(),
        };
        if let Err(error) = changed.emit(&app) {
            tracing::warn!(%error, "could not send questions_answered to the webview");
        }
    }
    sent
}

/// Sends `option` to `inbox`'s session as the answer to session `key`'s wait that began at
/// `since`, through `outbox`, at most once per wait (module docs). Returns the result, and whether the wait is now answered from Nakama
/// (sent, or it may have arrived), so every window should hear of it.
async fn send_answer(
    outbox: &Outbox,
    answers: &Answers,
    inbox: &Inbox,
    key: &SessionKey,
    since: Timestamp,
    option: &str,
) -> (Result<(), AnswerError>, bool) {
    let pid = match target(inbox, since, option) {
        Ok(target) => target,
        Err(error) => return (Err(error), false),
    };
    if let Err(error) = answers.claim(key, since, option) {
        return (Err(error), false);
    }
    match outbox
        .send(&key.id, inbox.socket.as_deref(), Some(pid), option)
        .await
    {
        Ok(_) => (Ok(()), true),
        Err(error) => {
            tracing::warn!(%error, "could not post an answer to the session");
            let kept = error.may_have_arrived();
            if !kept {
                answers.release(key, since);
            }
            (Err(answer_error(error)), kept)
        }
    }
}

/// Lists the questions answered from Nakama, oldest first.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn list_answered_questions(answers: State<'_, Answers>) -> Vec<AnsweredQuestion> {
    answers.list()
}

/// The agent PID to post `option` to, when `inbox`'s session still waits on the end-of-turn
/// question that began at `since` and it offers `option`. A newer question is another wait: an
/// option picked on the older one's card does not answer it.
fn target(inbox: &Inbox, since: Timestamp, option: &str) -> Result<u32, AnswerError> {
    let summary = &inbox.summary;
    let asking = summary.status == SessionStatus::NeedsYou
        && summary.attentions.iter().any(|wait| {
            wait.agent_id.is_none()
                && wait.since == since
                && matches!(
                    &wait.request,
                    AttentionRequest::Question {
                        origin: QuestionOrigin::EndOfTurn,
                        options,
                        ..
                    } if options.iter().any(|offered| offered.label == option)
                )
        });
    if !asking {
        return Err(AnswerError::NotAsking);
    }
    if summary.permission_mode.as_deref() == Some(BYPASS_PERMISSIONS) {
        return Err(AnswerError::SkipsPrompts);
    }
    let running = summary
        .process
        .is_some_and(|process| process.liveness == ProcessLiveness::Running);
    match inbox.pid {
        Some(pid) if running => Ok(pid),
        _ => Err(AnswerError::NotLive),
    }
}

/// The permission mode of a session that skips permission prompts, as Claude Code names it.
const BYPASS_PERMISSIONS: &str = "bypassPermissions";

fn answer_error(error: MessageError) -> AnswerError {
    match error {
        MessageError::NoSocket => AnswerError::NoSocket,
        error => AnswerError::Failed {
            message: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests;
