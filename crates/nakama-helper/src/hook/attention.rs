//! What a session waits on the user for (HKH-3): permission prompts, `AskUserQuestion`, MCP
//! forms and peer messages held for approval (Q86), as [`AttentionRequest`]s, and the hooks that report them (the waits table in
//! [`super::mapping`]).

use nakama_schema::{
    AttentionOption, AttentionRequest, AttentionRequested, AttentionResolved, EventBody,
    HELD_MESSAGE, QuestionOrigin,
};

use super::payload::{AskedQuestion, FormSchema, HookPayload, ToolInput};
use super::summary::summary;

/// Claude Code's question tool.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// The `Notification` type of a permission prompt still open after 6 s (HKH-P1).
pub const PERMISSION_PROMPT: &str = "permission_prompt";

/// Whether the payload is a call to [`ASK_USER_QUESTION`].
pub fn asks_user(payload: &HookPayload) -> bool {
    payload.tool_name.as_deref() == Some(ASK_USER_QUESTION)
}

/// The event body of a hook that reports a wait, or `None` to send nothing: `PreToolUse` of
/// `AskUserQuestion`, `PermissionRequest`, `Notification`, `Elicitation` and
/// `ElicitationResult`. `in_desktop` when Claude Desktop's own Claude Code ran the hook: it
/// declines MCP forms itself (spec question Q47), so they send nothing.
pub fn body(hook_name: &str, payload: HookPayload, in_desktop: bool) -> Option<EventBody> {
    let HookPayload {
        prompt_id,
        tool_name,
        tool_use_id,
        tool_input,
        agent_id,
        notification_type,
        message,
        mcp_server_name,
        requested_schema,
        ..
    } = payload;
    let input_digest = tool_input.as_ref().and_then(|input| input.digest.clone());
    Some(match hook_name {
        "PreToolUse" => {
            let request = ask_user_question(&tool_name?, tool_input.as_ref())?;
            EventBody::AttentionRequested(AttentionRequested {
                tool_use_id,
                prompt_id,
                agent_id,
                input_digest,
                ..AttentionRequested::new(request)
            })
        }
        "PermissionRequest" => {
            let tool_name = tool_name?;
            let request = ask_user_question(&tool_name, tool_input.as_ref())
                .unwrap_or_else(|| permission(tool_name, tool_input));
            EventBody::AttentionRequested(AttentionRequested {
                prompt_id,
                agent_id,
                input_digest,
                ..AttentionRequested::new(request)
            })
        }
        // A peer message held for approval (Q86): its own wait, never a permission's reminder.
        "Notification"
            if notification_type.as_deref() == Some(PERMISSION_PROMPT)
                && message.as_deref() == Some(HELD_MESSAGE) =>
        {
            EventBody::AttentionRequested(AttentionRequested {
                prompt_id,
                ..AttentionRequested::new(AttentionRequest::HeldMessage { message })
            })
        }
        "Notification" if notification_type.as_deref() == Some(PERMISSION_PROMPT) => {
            EventBody::AttentionRequested(AttentionRequested {
                prompt_id,
                reminder: true,
                ..AttentionRequested::new(AttentionRequest::Permission {
                    tool_name: None,
                    summary: None,
                    message,
                })
            })
        }
        "Elicitation" if !in_desktop => EventBody::AttentionRequested(AttentionRequested {
            prompt_id,
            agent_id,
            mcp_server: mcp_server_name,
            ..AttentionRequested::new(elicitation(message, requested_schema))
        }),
        "ElicitationResult" if !in_desktop => EventBody::AttentionResolved(AttentionResolved {
            tool_use_id: None,
            prompt_id,
            mcp_server: Some(mcp_server_name?),
            no_reminder: false,
        }),
        _ => return None,
    })
}

/// A permission to run `tool_name`, with the call's one-line summary.
pub fn permission(tool_name: String, input: Option<ToolInput>) -> AttentionRequest {
    AttentionRequest::Permission {
        summary: summary(&tool_name, input),
        tool_name: Some(tool_name),
        message: None,
    }
}

/// The question of an `AskUserQuestion` call, `None` for any other tool.
///
/// A call can ask up to four questions; the first is the wait shown, with its options. The rest
/// are answered in the session. A call whose questions cannot be read still asks one, with no
/// text: Claude Code is waiting on the user either way.
pub fn ask_user_question(tool_name: &str, input: Option<&ToolInput>) -> Option<AttentionRequest> {
    if tool_name != ASK_USER_QUESTION {
        return None;
    }
    let first = input
        .and_then(|input| input.questions.as_deref())
        .and_then(<[AskedQuestion]>::first);
    Some(AttentionRequest::Question {
        origin: QuestionOrigin::AskUserQuestion,
        question: first
            .and_then(|asked| asked.question.clone())
            .unwrap_or_default(),
        options: first
            .and_then(|asked| asked.options.as_deref())
            .unwrap_or_default()
            .iter()
            .filter_map(|choice| {
                Some(AttentionOption {
                    label: choice.label.clone()?,
                    description: choice.description.clone(),
                })
            })
            .collect(),
        multi_select: first.and_then(|asked| asked.multi_select).unwrap_or(false),
    })
}

/// An MCP server's form (`Elicitation`): its message, and the choices of its fields. A field's
/// title describes each of its choices when the form has more than one field with choices.
pub fn elicitation(message: Option<String>, schema: Option<FormSchema>) -> AttentionRequest {
    let fields = schema.map(|schema| schema.fields).unwrap_or_default();
    let with_choices = fields
        .iter()
        .filter(|(_, field)| field.choices.as_ref().is_some_and(|c| !c.is_empty()))
        .count();
    let options = fields
        .into_iter()
        .flat_map(|(name, field)| {
            let title = (with_choices > 1).then(|| field.title.unwrap_or(name));
            field
                .choices
                .unwrap_or_default()
                .into_iter()
                .map(move |label| AttentionOption {
                    label,
                    description: title.clone(),
                })
        })
        .collect();
    AttentionRequest::Question {
        origin: QuestionOrigin::McpElicitation,
        question: message.unwrap_or_default(),
        options,
        multi_select: false,
    }
}
