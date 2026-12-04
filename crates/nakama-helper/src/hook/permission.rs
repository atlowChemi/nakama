//! Holding `PermissionRequest` for the app's decision (RPL-1, PRD 09 FR-1 to FR-3).
//!
//! Claude Code shows its own permission prompt for as long as the hook runs, and ends the hook
//! with `SIGTERM` as soon as the user answers there (RPL-P1). So the helper can hold the request
//! until the user answers anywhere (spec question Q82):
//!
//! 1. It sends the attention event with a `permission_decision` request ([`hold`]) and keeps the
//!    connection open.
//! 2. The app answers allow or deny when the user decides in Nakama, and `undecided` when the
//!    request stops being on offer (it was answered in the session, or the session moved on).
//! 3. The helper prints Claude Code's decision output for allow and deny ([`decision_output`]),
//!    and [`NO_DECISION`] for anything else.
//!
//! The hold has no time limit of Nakama's own: it waits about as long as Claude Code lets the hook
//! run, the `timeout` the installer writes on the entry
//! ([`nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`]), less [`HOLD_MARGIN`]. The request
//! carries that as its `timeout_ms` (spec question Q82), and the helper reads a little longer
//! ([`ANSWER_GRACE`]), so the app's wait ends first and it knows the hold timed out. When the
//! user answers in the session, Claude Code's `SIGTERM` ends the process at once, printing
//! nothing; the app sees the connection close, drops the request, and closes the wait. A
//! question is different (probe Q-8): answered in the session, its hook is neither signalled nor
//! ended, so the app answers `undecided` once the session's next event (the call's `PostToolUse`,
//! or the turn ending) shows it was answered, and the helper prints [`NO_DECISION`].
//!
//! `AskUserQuestion` fires `PermissionRequest` too (HKH-3). A call with exactly one question that
//! takes one option is held as a question (spec question Q84, [`Hold::Question`]): when the user
//! picks an option in Nakama, the app answers [`Decision::Answer`], and the helper allows the call
//! with the answer in its input ([`answer_output`]): the call's own `tool_input`, as Claude Code
//! sent it, with `answers` set to `{"<question>": "<option>"}`. The input is read from the
//! payload for this output only and never sent to Nakama. Any other decision on a question, or an
//! option the question does not offer, is no decision. The user may answer in their own words
//! instead ("Other", as Claude Code's own picker offers): the app answers [`Decision::Other`], and
//! the helper puts the words in `answers` as typed ([`other_output`]); Claude Code takes an answer
//! that is not one of the labels and Claude reads it word for word (probe Q-7). Blank words are no
//! decision. **Unconfirmed:** that Claude Code takes
//! the answer this way is what the RPL-P4 probe checks; until it does, this is a draft.
//!
//! What is never held ([`hold_for`]): an `AskUserQuestion` with several questions or several
//! choices to pick (one button cannot answer it), and requests from anything but Claude Code
//! itself, which may not show a prompt of their own while the hook runs. For those the helper
//! prints [`NO_DECISION`] at once. Allowing is always for this one call: the output never carries
//! `updatedPermissions`, so no permission rule is ever written (FR-3).

use std::path::PathBuf;
use std::time::Duration;

use nakama_schema::request::is_blank;
use nakama_schema::{
    Batch, Decision, Message, PermissionDecision, PermissionDecisionRequest, ReportingTool,
    Request, RequestBody, ResponseBody, SCHEMA_VERSION, SessionEvent,
};
use serde::Serialize;
use serde_json::{Map, Value};

use super::attention::ASK_USER_QUESTION;
use super::payload::ToolInput;
use crate::deadline::Budgets;
use crate::transport;

/// The hook whose stdout Claude Code reads as a permission decision (PRD 04 FR-4).
pub const HOOK: &str = "PermissionRequest";

/// What `PermissionRequest` prints for no decision: Claude Code then shows (or keeps showing) its
/// own prompt. Empty stdout does the same (RPL-P1), so a run the watchdog or a signal ends still
/// falls through; the helper prints this on every path it controls.
pub const NO_DECISION: &[u8] = b"{}";

/// What Claude is told when the user denies a call from Nakama. Claude reports it word for word.
pub const DENY_MESSAGE: &str = "The user denied this tool call from Nakama.";

/// Environment variable that replaces the hold time with its value in milliseconds, in debug
/// builds only, so tests of a hold nobody answers end in seconds. Release builds ignore it.
#[cfg(debug_assertions)]
pub const HOLD_ENV: &str = "NAKAMA_PERMISSION_HOLD_MS";

/// How long past the hold the watchdog waits before it ends the run: the hold's own read timeout
/// ends it first.
const WATCHDOG_MARGIN: Duration = Duration::from_secs(1);

/// How much shorter than the hook's `timeout` the hold is (spec question Q82): the request times
/// out in the app, and the helper prints its answer, before Claude Code ends the hook. So the
/// app sees a hang-up only when the user answered in the session.
pub const HOLD_MARGIN: Duration = Duration::from_secs(30);

/// How long past the request's `timeout_ms` the helper still reads for the answer, at most
/// ([`answer_grace`]). The app's timer starts once the batch is stored, a moment after the
/// helper's, so the helper waits a little longer and the app gives up first.
pub const ANSWER_GRACE: Duration = Duration::from_secs(2);

/// The grace after a hold of `wait`: [`ANSWER_GRACE`], or a tenth of a shorter hold's time (the
/// short holds tests set with [`HOLD_ENV`]).
fn answer_grace(wait: Duration) -> Duration {
    ANSWER_GRACE.min(wait / 10)
}

/// What a `PermissionRequest` is held for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// A permission to run one tool call: allow or deny ([`decision_output`]).
    Permission,
    /// An `AskUserQuestion` with one question that takes one option: answered with an option
    /// ([`answer_output`], Q84).
    Question,
}

/// What the helper holds a `PermissionRequest` from `tool` for `tool_name` with `input` for, or
/// `None` to print [`NO_DECISION`] at once.
pub fn hold_for(
    tool: &ReportingTool,
    tool_name: Option<&str>,
    input: Option<&ToolInput>,
) -> Option<Hold> {
    match (tool, tool_name) {
        (ReportingTool::ClaudeCode, Some(ASK_USER_QUESTION)) => {
            one_pick(input).then_some(Hold::Question)
        }
        // Bypass mode never fires `PermissionRequest` (RPL-P1), so whatever fires it shows a prompt.
        (ReportingTool::ClaudeCode, Some(_)) => Some(Hold::Permission),
        _ => None,
    }
}

/// Whether an `AskUserQuestion` input asks exactly one question, with options, of which one is
/// picked: what one button in Nakama can answer.
fn one_pick(input: Option<&ToolInput>) -> bool {
    let Some([asked]) = input.and_then(|input| input.questions.as_deref()) else {
        return false;
    };
    asked.question.is_some()
        && !asked.multi_select.unwrap_or(false)
        && asked
            .options
            .as_deref()
            .is_some_and(|options| options.iter().any(|option| option.label.is_some()))
}

/// The `tool_input` object of a `PermissionRequest` payload, as Claude Code sent it: what an
/// answered question's output gives back with its answer ([`answer_output`]), every field kept.
/// `None` when the payload has no object there.
///
/// Claude Code checks `updatedInput` against the tool's own schema, and treats one that fails as
/// a denial, not as no decision: the question is lost (probe Q-9). So the answer is only ever
/// the call's own input plus `answers`, never one rebuilt from the parts the helper reads; when
/// there is no such input, the helper makes no decision and the session shows its own picker.
pub fn raw_input(payload: &[u8]) -> Option<Map<String, Value>> {
    #[derive(serde::Deserialize)]
    struct Raw {
        tool_input: Option<Map<String, Value>>,
    }
    serde_json::from_slice::<Raw>(payload).ok()?.tool_input
}

/// How long a request is held: [`HOLD_MARGIN`] less than Claude Code lets the hook run
/// ([`nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS`]), or, in debug builds only, the
/// value of [`HOLD_ENV`].
pub fn hold_time() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var(HOLD_ENV)
        .ok()
        .and_then(|millis| millis.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    Duration::from_secs(u64::from(
        nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS,
    ))
    .saturating_sub(HOLD_MARGIN)
}

/// Sends `event` (the attention) with a `permission_decision` request for it to the socket at
/// `path`, asking the app to answer within `wait`, and waits up to `wait` plus its grace
/// ([`answer_grace`]) for the decision. `None` when there is none (rejected, no app, no answer).
pub fn hold(
    path: PathBuf,
    event: SessionEvent,
    budgets: &Budgets,
    wait: Duration,
) -> Option<Decision> {
    let request = request(&event.id, super::event_id(), wait);
    let id = request.id.clone();
    let batch = Batch::with_request(vec![Message::SessionEvent(event)], request);
    // The hold outlasts the run's usual budget by design.
    let read = wait + answer_grace(wait);
    crate::watchdog::extend(budgets.connect + budgets.write + read + WATCHDOG_MARGIN);
    let response = transport::exchange(path, &batch, budgets, read)?;
    if response.id != id {
        return None;
    }
    match response.body {
        ResponseBody::PermissionDecision(PermissionDecision { decision }) => Some(decision),
        ResponseBody::Rejected(_) => None,
    }
}

/// What to print for `decision` on a request held for `hold`; `input` is the call's own
/// `tool_input` ([`raw_input`]), which only a question's answer reads. `None` prints
/// [`NO_DECISION`].
pub fn output(
    hold: Hold,
    decision: Decision,
    input: Option<Map<String, Value>>,
) -> Option<Vec<u8>> {
    match (hold, decision) {
        (Hold::Permission, decision @ (Decision::Allow | Decision::Deny)) => {
            decision_output(&decision)
        }
        (Hold::Question, Decision::Answer { option }) => answer_output(input?, &option),
        (Hold::Question, Decision::Other { text }) => other_output(input?, &text),
        _ => None,
    }
}

/// Claude Code's output allowing an `AskUserQuestion` call answered with `option` (Q84): its own
/// `input` with `answers` set to `{"<question>": "<option>"}`, the question's text as the input
/// has it. `None` unless the input asks one question offering exactly that option.
pub fn answer_output(input: Map<String, Value>, option: &str) -> Option<Vec<u8>> {
    let offered = the_question(&input)?
        .get("options")?
        .as_array()?
        .iter()
        .any(|choice| choice.get("label").and_then(Value::as_str) == Some(option));
    if !offered {
        return None;
    }
    answered(input, option)
}

/// Claude Code's output allowing an `AskUserQuestion` call answered in the user's own words
/// ("Other"): as [`answer_output`], with `text` as typed, whether or not it is an option's label.
/// `None` for blank words, or unless the input asks one question.
pub fn other_output(input: Map<String, Value>, text: &str) -> Option<Vec<u8>> {
    if is_blank(text) {
        return None;
    }
    answered(input, text)
}

/// Whether the helper can answer `input`, the call's own input as sent ([`raw_input`]): it asks
/// exactly one question, an object whose `question` is text, that takes one option
/// (`multiSelect` absent or `false`) of at least one labelled. A question is held only then, so
/// one the helper cannot answer is never shown as answered while the session still asks.
pub fn answerable(input: &Map<String, Value>) -> bool {
    the_question(input).is_some_and(|asked| {
        asked
            .get("options")
            .and_then(Value::as_array)
            .is_some_and(|options| {
                options
                    .iter()
                    .any(|option| option.get("label").and_then(Value::as_str).is_some())
            })
    })
}

/// The one question `input` asks, as sent: exactly one, an object whose `question` is text and
/// whose `multiSelect` is absent or `false`. `None` otherwise.
fn the_question(input: &Map<String, Value>) -> Option<&Map<String, Value>> {
    let [asked] = input.get("questions")?.as_array()?.as_slice() else {
        return None;
    };
    let asked = asked.as_object()?;
    asked.get("question")?.as_str()?;
    matches!(asked.get("multiSelect"), None | Some(Value::Bool(false))).then_some(asked)
}

/// `input` with `answers` set to `{"<question>": "<answer>"}`, allowed: the output of
/// [`answer_output`] and [`other_output`]. Every other field of `input` is kept as it is,
/// `questions` included (probe Q-9). `None` unless the input is [`answerable`], the rule the hold
/// is judged by.
fn answered(mut input: Map<String, Value>, answer: &str) -> Option<Vec<u8>> {
    if !answerable(&input) {
        return None;
    }
    let question = the_question(&input)?.get("question")?.as_str()?.to_owned();
    let mut answers = Map::new();
    answers.insert(question, Value::from(answer));
    input.insert("answers".to_owned(), Value::Object(answers));
    serde_json::to_vec(&Output {
        hook_specific_output: Specific {
            hook_event_name: HOOK,
            decision: Behavior::AllowWith {
                updated_input: input,
            },
        },
    })
    .ok()
}

/// The request asking the app to decide on the attention event `event_id`, waiting `wait`.
fn request(event_id: &str, id: String, wait: Duration) -> Request {
    Request {
        schema_version: SCHEMA_VERSION,
        id,
        timeout_ms: u32::try_from(wait.as_millis()).unwrap_or(u32::MAX),
        body: RequestBody::PermissionDecision(PermissionDecisionRequest {
            event_id: event_id.to_owned(),
        }),
    }
}

/// Claude Code's `PermissionRequest` output for `decision` (RPL-P1), or `None` for
/// [`Decision::Undecided`] and an answer (which only a question takes, [`answer_output`]). Allow
/// never carries `updatedPermissions`, so it is for this call only, and deny never carries
/// `interrupt`, so Claude goes on with the turn.
pub fn decision_output(decision: &Decision) -> Option<Vec<u8>> {
    let decision = match decision {
        Decision::Allow => Behavior::Allow,
        Decision::Deny => Behavior::Deny {
            message: DENY_MESSAGE,
        },
        Decision::Undecided | Decision::Answer { .. } | Decision::Other { .. } => return None,
    };
    serde_json::to_vec(&Output {
        hook_specific_output: Specific {
            hook_event_name: HOOK,
            decision,
        },
    })
    .ok()
}

/// Claude Code's hook output, as much of it as a decision needs.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    hook_specific_output: Specific,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Specific {
    hook_event_name: &'static str,
    decision: Behavior,
}

#[derive(Serialize)]
#[serde(tag = "behavior", rename_all = "lowercase")]
enum Behavior {
    Allow,
    Deny {
        message: &'static str,
    },
    /// Allow, with the call's input replaced (an answered question).
    #[serde(rename = "allow")]
    AllowWith {
        #[serde(rename = "updatedInput")]
        updated_input: Map<String, Value>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact outputs RPL-P1 saw Claude Code honour.
    #[test]
    fn outputs_match_what_claude_code_honours() {
        assert_eq!(
            String::from_utf8(decision_output(&Decision::Allow).unwrap()).unwrap(),
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#
        );
        assert_eq!(
            String::from_utf8(decision_output(&Decision::Deny).unwrap()).unwrap(),
            format!(
                r#"{{"hookSpecificOutput":{{"hookEventName":"PermissionRequest","decision":{{"behavior":"deny","message":"{DENY_MESSAGE}"}}}}}}"#
            )
        );
        assert_eq!(decision_output(&Decision::Undecided), None);
    }

    /// PRD 09 FR-3: nothing printed can write a permission rule.
    #[test]
    fn no_output_writes_a_rule() {
        for decision in [Decision::Allow, Decision::Deny] {
            let text = String::from_utf8(decision_output(&decision).unwrap()).unwrap();
            for field in ["updatedPermissions", "addRules", "destination", "interrupt"] {
                assert!(!text.contains(field), "{decision:?}: {text}");
            }
        }
    }

    #[test]
    fn only_claude_codes_permissions_are_held() {
        let claude = ReportingTool::ClaudeCode;
        assert_eq!(
            hold_for(&claude, Some("Bash"), None),
            Some(Hold::Permission)
        );
        assert_eq!(
            hold_for(&claude, Some("mcp__server__tool"), None),
            Some(Hold::Permission)
        );
        assert_eq!(hold_for(&claude, Some(ASK_USER_QUESTION), None), None);
        assert_eq!(hold_for(&claude, None, None), None);
        for tool in [
            ReportingTool::ClaudeCodeBackgroundJob,
            ReportingTool::OtherAgent {
                name: "other".into(),
            },
            ReportingTool::Unknown { process_name: None },
        ] {
            assert_eq!(hold_for(&tool, Some("Bash"), None), None, "{tool:?}");
        }
    }

    #[test]
    fn the_request_names_the_attention_and_the_hold() {
        let request = request("event-1", "request-1".into(), Duration::from_hours(24));
        assert_eq!(request.timeout_ms, 86_400_000);
        assert_eq!(request.id, "request-1");
        assert_eq!(
            request.body,
            RequestBody::PermissionDecision(PermissionDecisionRequest {
                event_id: "event-1".into()
            })
        );
        let huge = super::request("e", "r".into(), Duration::from_secs(u64::MAX / 2));
        assert_eq!(huge.timeout_ms, u32::MAX);
    }

    /// The hold ends a margin before the installed hook's timeout (Q82), and the helper's whole
    /// wait, grace and watchdog included, still ends before it. The app's ceiling never cuts the
    /// hold short.
    #[test]
    fn the_hold_ends_before_the_installed_timeout() {
        let installed = Duration::from_secs(u64::from(
            nakama_schema::hooks::PERMISSION_REQUEST_TIMEOUT_SECS,
        ));
        let hold = installed.saturating_sub(HOLD_MARGIN);
        assert!(hold + ANSWER_GRACE + WATCHDOG_MARGIN + Duration::from_secs(10) < installed);
        assert!(
            hold <= Duration::from_millis(u64::from(nakama_schema::limits::MAX_REQUEST_WAIT_MS))
        );
        if std::env::var_os(HOLD_ENV).is_none() {
            assert_eq!(hold_time(), hold);
        }
        assert_eq!(answer_grace(hold), ANSWER_GRACE);
        assert_eq!(
            answer_grace(Duration::from_millis(100)),
            Duration::from_millis(10)
        );
    }

    fn ask(json: &str) -> ToolInput {
        serde_json::from_str(json).unwrap()
    }

    const ONE_QUESTION: &str = r#"{"questions":[{"question":"Which name?","header":"Name","multiSelect":false,"options":[{"label":"stream","description":"Matches the crate"},{"label":"feed"}]}]}"#;

    /// Q84: one question taking one option is held; anything one button cannot answer is not.
    #[test]
    fn only_an_ask_user_question_one_button_answers_is_held() {
        let claude = ReportingTool::ClaudeCode;
        let held = |json: &str| hold_for(&claude, Some(ASK_USER_QUESTION), Some(&ask(json)));
        assert_eq!(held(ONE_QUESTION), Some(Hold::Question));
        let several = r#"{"questions":[{"question":"A?","options":[{"label":"x"}]},{"question":"B?","options":[{"label":"y"}]}]}"#;
        let multi =
            r#"{"questions":[{"question":"A?","multiSelect":true,"options":[{"label":"x"}]}]}"#;
        let no_options = r#"{"questions":[{"question":"A?","options":[]}]}"#;
        let no_text = r#"{"questions":[{"options":[{"label":"x"}]}]}"#;
        for json in [several, multi, no_options, no_text, "{}"] {
            assert_eq!(held(json), None, "{json}");
        }
        assert_eq!(
            hold_for(
                &ReportingTool::ClaudeCodeBackgroundJob,
                Some(ASK_USER_QUESTION),
                Some(&ask(ONE_QUESTION))
            ),
            None
        );
    }

    fn input(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    /// The answer goes back in the call's own input, keyed by its question's text.
    #[test]
    fn an_answer_allows_the_call_with_its_input_and_the_answer() {
        let printed = output(
            Hold::Question,
            Decision::Answer {
                option: "feed".into(),
            },
            Some(input(ONE_QUESTION)),
        )
        .unwrap();
        let printed: Value = serde_json::from_slice(&printed).unwrap();
        let mut expected = input(ONE_QUESTION);
        expected.insert(
            "answers".into(),
            serde_json::json!({ "Which name?": "feed" }),
        );
        assert_eq!(
            printed,
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": { "behavior": "allow", "updatedInput": expected }
                }
            })
        );
        let text = String::from_utf8(serde_json::to_vec(&printed).unwrap()).unwrap();
        for field in ["updatedPermissions", "addRules", "interrupt"] {
            assert!(!text.contains(field), "{text}");
        }
    }

    /// Anything but an offered option, and any decision that does not fit the hold, is none.
    #[test]
    fn a_question_takes_only_an_offered_option_and_a_permission_never_an_option() {
        let answer = |option: &str| Decision::Answer {
            option: option.into(),
        };
        let question = |decision| output(Hold::Question, decision, Some(input(ONE_QUESTION)));
        assert_eq!(question(answer("Feed")), None);
        assert_eq!(question(answer("timeline")), None);
        for decision in [Decision::Allow, Decision::Deny, Decision::Undecided] {
            assert_eq!(question(decision), None);
        }
        assert_eq!(output(Hold::Question, answer("feed"), None), None);
        assert_eq!(output(Hold::Permission, answer("feed"), None), None);
        assert_eq!(
            output(Hold::Permission, Decision::Allow, None),
            decision_output(&Decision::Allow)
        );
    }

    /// "Other": the user's own words go back as typed, a label or not; blank words, or words on
    /// a permission, are none.
    #[test]
    fn other_words_answer_the_question_as_typed() {
        let other = |text: &str| Decision::Other { text: text.into() };
        let printed = output(
            Hold::Question,
            other(" Call it \"pipe\" "),
            Some(input(ONE_QUESTION)),
        )
        .unwrap();
        let printed: Value = serde_json::from_slice(&printed).unwrap();
        assert_eq!(
            printed["hookSpecificOutput"]["decision"]["updatedInput"]["answers"],
            serde_json::json!({ "Which name?": " Call it \"pipe\" " })
        );
        assert_eq!(
            printed["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
        // A label typed in full is still the user's words.
        assert!(output(Hold::Question, other("feed"), Some(input(ONE_QUESTION))).is_some());
        for text in ["", " ", "\n\t", "\u{85}", "\u{feff}"] {
            assert_eq!(
                output(Hold::Question, other(text), Some(input(ONE_QUESTION))),
                None,
                "{text:?}"
            );
        }
        assert_eq!(output(Hold::Question, other("feed"), None), None);
        assert_eq!(output(Hold::Permission, other("yes"), None), None);
        assert_eq!(decision_output(&other("yes")), None);
    }

    /// Probe Q-9: the output's `updatedInput` is the call's own input, every field as sent
    /// (unknown ones too), plus `answers`; nothing is rebuilt or dropped.
    #[test]
    fn the_answer_is_the_calls_own_input_plus_answers() {
        let sent = r#"{"questions":[{"question":"Which name?","header":"Name","multiSelect":false,"options":[{"label":"stream","description":"Matches the crate","preview":{"kind":"text","lines":[1,2.5,null]}},{"label":"feed"}],"extra":true}],"metadata":{"source":"plan","n":12345678901234,"x":-0.125},"answers":{"Which name?":"stale"},"unknown":[{"a":"\u00e9\ud83d\ude00"}]}"#;
        for decision in [
            Decision::Answer {
                option: "feed".into(),
            },
            Decision::Other {
                text: "pipe".into(),
            },
        ] {
            let printed = output(Hold::Question, decision.clone(), Some(input(sent))).unwrap();
            let printed: Value = serde_json::from_slice(&printed).unwrap();
            let mut updated = printed["hookSpecificOutput"]["decision"]["updatedInput"].clone();
            let answers = updated.as_object_mut().unwrap().remove("answers").unwrap();
            let mut original: Value = serde_json::from_str(sent).unwrap();
            original.as_object_mut().unwrap().remove("answers");
            assert_eq!(updated, original, "{decision:?}");
            assert_eq!(answers.as_object().unwrap().len(), 1, "{decision:?}");
        }
    }

    /// Probe Q-9: an input the helper cannot answer from whole is no decision, never a partial
    /// `updatedInput`, so the session shows its own picker.
    #[test]
    fn an_input_it_cannot_answer_from_whole_is_no_decision() {
        let decisions = [
            Decision::Answer {
                option: "feed".into(),
            },
            Decision::Other {
                text: "pipe".into(),
            },
        ];
        let inputs = [
            r#"{"answers":{"Which name?":"feed"}}"#,
            r#"{"questions":"Which name?"}"#,
            r#"{"questions":[]}"#,
            r#"{"questions":[{"options":[{"label":"feed"}]}]}"#,
            r#"{"questions":[{"question":7,"options":[{"label":"feed"}]}]}"#,
            r#"{"questions":[{"question":"A?","options":[{"label":"feed"}]},{"question":"B?","options":[{"label":"feed"}]}]}"#,
        ];
        for decision in &decisions {
            assert_eq!(output(Hold::Question, decision.clone(), None), None);
            for json in inputs {
                assert_eq!(
                    output(Hold::Question, decision.clone(), Some(input(json))),
                    None,
                    "{decision:?} {json}"
                );
            }
        }
        // No `tool_input` object in the payload, or not JSON: no input at all.
        for payload in [
            &br#"{"tool_input":null}"#[..],
            br#"{"tool_input":[1]}"#,
            b"{",
        ] {
            assert_eq!(raw_input(payload), None);
        }
    }

    /// Review: the lenient copy the hold is judged by skips what it cannot read, so the input as
    /// sent decides too. A question the helper could not answer from it is never held.
    #[test]
    fn only_an_input_it_can_answer_as_sent_is_answerable() {
        assert!(answerable(&input(ONE_QUESTION)));
        let unanswerable = [
            r#"{"questions":[{"question":"A?","options":[{"label":"x"}]},5]}"#,
            r#"{"questions":[5,{"question":"A?","options":[{"label":"x"}]}]}"#,
            r#"{"questions":[{"question":"A?","multiSelect":"true","options":[{"label":"x"}]}]}"#,
            r#"{"questions":[{"question":"A?","multiSelect":true,"options":[{"label":"x"}]}]}"#,
            r#"{"questions":[{"question":"A?","multiSelect":null,"options":[{"label":"x"}]}]}"#,
            r#"{"questions":[{"question":"A?","options":[{"label":7}]}]}"#,
            r#"{"questions":[{"question":"A?","options":"x"}]}"#,
            r#"{"questions":[{"question":"A?"}]}"#,
            r#"{"questions":[{"question":["A?"],"options":[{"label":"x"}]}]}"#,
            r#"{"questions":["A?"]}"#,
        ];
        for json in unanswerable {
            assert!(!answerable(&input(json)), "{json}");
            for decision in [
                Decision::Answer { option: "x".into() },
                Decision::Other { text: "y".into() },
            ] {
                assert_eq!(
                    output(Hold::Question, decision, Some(input(json))),
                    None,
                    "{json}"
                );
            }
        }
        assert!(answerable(&input(
            r#"{"questions":[{"question":"A?","multiSelect":false,"options":[{"label":"x"},5]}]}"#
        )));
    }

    #[test]
    fn the_raw_input_is_the_payloads_tool_input_object() {
        let payload =
            format!(r#"{{"hook_event_name":"PermissionRequest","tool_input":{ONE_QUESTION}}}"#);
        assert_eq!(raw_input(payload.as_bytes()), Some(input(ONE_QUESTION)));
        assert_eq!(raw_input(br#"{"tool_input":"text"}"#), None);
        assert_eq!(raw_input(b"{}"), None);
    }
}
