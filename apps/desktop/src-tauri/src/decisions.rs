//! Permission decisions for the webview (RPL-1, PRD 09 FR-1 to FR-6): the permission requests the
//! hook helper holds, and the typed command that answers one. RPL-2 builds the UI on these.
//!
//! The requests live in [`Decisions`] (`nakama_core::replies::permission`), which answers the
//! ingest server's requests and follows each committed batch's sessions. A request is pending
//! from when the helper asks until the user decides here, the helper stops waiting (the user
//! answered in the session), or the session moves on. Each change is sent as
//! [`PendingPermissionsChanged`].
//!
//! A pending request belongs to the session's open permission attention of the same agent
//! (`agent_id`, `None` for the main agent): an agent asks for one thing at a time. An attention
//! with no pending request can only be answered in the session. When a request ends (decided here,
//! or the helper hung up because the session answered), [`Decisions`] writes the wait's own
//! `attention.resolved`, so the attention closes at once and the session leaves Needs you.
//! [`Decisions`] also remembers the last requests decided here ([`DecidedPermission`]) and sends
//! them with every change, so Home and the popover both say what was chosen.

use nakama_core::replies::permission::{self, Choice, DecidedRequest, Decisions, PendingDecision};
use nakama_schema::{SessionKey, Timestamp};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime, State};
use tauri_specta::Event;

/// A held permission request the user can answer from Nakama.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PendingPermission {
    /// What `decide_permission` takes: the id of the request's `attention.requested` event.
    pub id: String,
    /// The session that asks.
    pub session: SessionKey,
    /// The sub-agent that asks; `None` for the main agent. The session's open permission
    /// attention with the same `agent_id` is this request's.
    pub agent_id: Option<String>,
    /// The tool the permission is for.
    pub tool_name: Option<String>,
    /// When the session asked, in microseconds since 1970.
    pub asked: Timestamp,
    /// When the wait this request answers began, in microseconds since 1970: the `since` of the
    /// session's open attention it belongs to. A card matches a request to its wait by it, and
    /// every command that answers the request takes it back, so a stale card never answers the
    /// agent's next request.
    pub wait: Timestamp,
}

impl From<PendingDecision> for PendingPermission {
    fn from(decision: PendingDecision) -> Self {
        Self {
            id: decision.id,
            session: decision.session,
            agent_id: decision.agent_id,
            tool_name: decision.tool_name,
            asked: decision.asked,
            wait: decision.wait,
        }
    }
}

/// A permission request decided in Nakama, remembered after it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct DecidedPermission {
    /// The request as it was pending.
    pub request: PendingPermission,
    /// What the user chose.
    pub choice: PermissionChoice,
}

impl DecidedPermission {
    /// `decided` as the webview sees it; `None` for a held question answered with an option or
    /// with the user's own words, which the question's card follows on its own (Q84).
    fn of(decided: DecidedRequest) -> Option<Self> {
        let choice = match decided.choice {
            Choice::Allow => PermissionChoice::Allow,
            Choice::Deny => PermissionChoice::Deny,
            Choice::Answer(_) | Choice::Other(_) => return None,
        };
        Some(Self {
            request: decided.request.into(),
            choice,
        })
    }
}

/// The pending permissions and the recent decisions, as `list_pending_permissions` gives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PermissionRequests {
    /// Every pending permission, the oldest first.
    pub pending: Vec<PendingPermission>,
    /// The last requests decided in Nakama, the oldest first.
    pub decided: Vec<DecidedPermission>,
}

fn convert(pending: Vec<PendingDecision>) -> Vec<PendingPermission> {
    pending.into_iter().map(PendingPermission::from).collect()
}

fn convert_decided(decided: Vec<DecidedRequest>) -> Vec<DecidedPermission> {
    decided
        .into_iter()
        .filter_map(DecidedPermission::of)
        .collect()
}

/// The user's answer to a pending permission. Allowing is for this one call only (PRD 09 FR-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PermissionChoice {
    /// "Allow once": run the tool call.
    Allow,
    /// Do not run it.
    Deny,
}

impl From<PermissionChoice> for Choice {
    fn from(choice: PermissionChoice) -> Self {
        match choice {
            PermissionChoice::Allow => Self::Allow,
            PermissionChoice::Deny => Self::Deny,
        }
    }
}

/// Why `decide_permission` did nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecideError {
    /// The request is no longer pending: it was answered in the session, the session moved on,
    /// or it was answered here already. The card resolves with the session's next change.
    NotPending,
    /// The answer does not fit the request: an option for a permission, or allow or deny for a
    /// held question, or a label the question does not offer. It stays pending.
    Mismatch,
    /// The words typed for "Other" are blank. It stays pending.
    Empty,
    /// The words typed for "Other" are longer than 20,000 characters. It stays pending.
    TooLong,
}

impl From<permission::DecideError> for DecideError {
    fn from(error: permission::DecideError) -> Self {
        match error {
            permission::DecideError::NotPending => Self::NotPending,
            permission::DecideError::Mismatch => Self::Mismatch,
            permission::DecideError::Empty => Self::Empty,
            permission::DecideError::TooLong => Self::TooLong,
        }
    }
}

/// The pending permissions or the recent decisions changed: replace both lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, tauri_specta::Event)]
pub struct PendingPermissionsChanged {
    /// Every pending permission, the oldest first.
    pub pending: Vec<PendingPermission>,
    /// The last requests decided in Nakama, the oldest first.
    pub decided: Vec<DecidedPermission>,
}

/// Sends [`PendingPermissionsChanged`] to the webview each time `decisions` changes.
pub fn emit_changes<R: Runtime>(app: &AppHandle<R>, decisions: &Decisions) {
    let app = app.clone();
    decisions.on_change(move |pending, decided| {
        let changed = PendingPermissionsChanged {
            pending: convert(pending),
            decided: convert_decided(decided),
        };
        if let Err(error) = changed.emit(&app) {
            tracing::warn!(%error, "could not send pending_permissions_changed to the webview");
        }
    });
}

/// Lists the pending permissions and the recent decisions, the oldest first.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state by value"
)]
pub fn list_pending_permissions(decisions: State<'_, Decisions>) -> PermissionRequests {
    PermissionRequests {
        pending: convert(decisions.pending()),
        decided: convert_decided(decisions.decided()),
    }
}

/// Answers the pending permission `id`, held for the wait that began at `wait`: the session's
/// hook gets the decision at once. Rejects with a `DecideError` when it is no longer pending, or
/// is held for another wait.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state and arguments by value"
)]
pub fn decide_permission(
    decisions: State<'_, Decisions>,
    id: String,
    wait: Timestamp,
    choice: PermissionChoice,
) -> Result<(), DecideError> {
    decisions
        .decide(&id, wait, choice.into())
        .map_err(DecideError::from)
}

#[cfg(test)]
mod tests {
    use tauri::Manager;

    use super::*;

    #[test]
    fn an_unknown_request_is_not_pending() {
        let app = tauri::test::mock_app();
        app.manage(Decisions::new());
        let decisions = app.state::<Decisions>();
        assert_eq!(
            list_pending_permissions(decisions.clone()),
            PermissionRequests {
                pending: Vec::new(),
                decided: Vec::new(),
            }
        );
        assert_eq!(
            decide_permission(
                decisions,
                "nothing".to_owned(),
                Timestamp::from_micros(0),
                PermissionChoice::Allow
            ),
            Err(DecideError::NotPending)
        );
    }

    #[test]
    fn choices_read_as_the_webview_sends_them() {
        let allow: PermissionChoice = serde_json::from_str("\"allow\"").unwrap();
        let deny: PermissionChoice = serde_json::from_str("\"deny\"").unwrap();
        assert_eq!(Choice::from(allow), Choice::Allow);
        assert_eq!(Choice::from(deny), Choice::Deny);
        assert_eq!(
            serde_json::to_value(PermissionChoice::Allow).unwrap(),
            serde_json::json!("allow")
        );
        assert_eq!(
            serde_json::to_value(DecideError::NotPending).unwrap(),
            serde_json::json!({"kind": "not_pending"})
        );
    }
}

/// Answers the held question `id` (an `AskUserQuestion`, spec question Q84), held for the wait
/// that began at `wait`, with the option
/// labelled `option`: the session's hook allows the call with that answer, if its question offers
/// it, else falls back to the session's own prompt. Rejects with a `DecideError` when it is no
/// longer pending, is held for another wait, or is not a question.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state and arguments by value"
)]
pub fn answer_held_question(
    decisions: State<'_, Decisions>,
    id: String,
    wait: Timestamp,
    option: String,
) -> Result<(), DecideError> {
    decisions
        .decide(&id, wait, Choice::Answer(option))
        .map_err(DecideError::from)
}

/// Answers the held question `id`, held for the wait that began at `wait`, in the user's own
/// words ("Other", as Claude Code's own picker offers): the session's hook allows the call with
/// `text` as the answer, as typed. Rejects with a `DecideError` when it is no longer pending, is
/// held for another wait or is not a question, or when `text` is blank or longer than 20,000
/// characters.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands commands their state and arguments by value"
)]
pub fn answer_held_question_in_words(
    decisions: State<'_, Decisions>,
    id: String,
    wait: Timestamp,
    text: String,
) -> Result<(), DecideError> {
    decisions
        .decide(&id, wait, Choice::Other(text))
        .map_err(DecideError::from)
}
