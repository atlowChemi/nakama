//! Parsing the CLI and Desktop fixtures (PRD 08 AC-1) and the probe's samples.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nakama_schema::{PlanChange, PlanStepStatus};

use super::{CLI, DESKTOP, DESKTOP_SUBAGENT, kind, parse};
use crate::transcript::{
    Answer, DecidedBy, Decision, InboxMessage, Item, ItemBody, MAX_INPUT_CHARS, Parser, PlanEdit,
    PromptAuthor, QuestionOutcome, SentMessages, TaskKind, ToolCall, ToolStatus, TranscriptKind,
    UPDATE_PLAN, WRAP_UP,
};

fn kinds(items: &[Item]) -> Vec<&'static str> {
    items.iter().map(kind).collect()
}

fn calls(items: &[Item]) -> Vec<&ToolCall> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::ToolCall(call) => Some(call),
            _ => None,
        })
        .collect()
}

fn bodies<'a, T>(items: &'a [Item], pick: impl Fn(&'a ItemBody) -> Option<&'a T>) -> Vec<&'a T> {
    items.iter().filter_map(|item| pick(&item.body)).collect()
}

#[test]
fn cli_items_come_in_transcript_order() {
    let parser = parse(CLI, TranscriptKind::Session);
    assert_eq!(
        kinds(parser.items()),
        [
            "prompt",
            "thinking",
            "text",
            "tool_call",
            "tool_call",
            "tool_call",
            "text",
            "prompt",
            "text",
            "prompt",
            "tool_call",
            "text",
            "task_result",
            "text",
            "prompt",
            "tool_call",
            "prompt",
            "text",
            "task_result",
            "peer_message",
            "text",
            "prompt",
            "question",
            "question",
            "interrupt",
            "compaction",
            "slash_command",
            "shell_command",
            "slash_command",
            "notice",
        ]
    );
    let ItemBody::Prompt(first) = &parser.items()[0].body else {
        panic!("a prompt first");
    };
    assert_eq!(first.author, PromptAuthor::Human);
    assert_eq!(
        first.text,
        "MARKER-PROMPT Read notes.txt, then replace apple with pear."
    );
}

#[test]
fn desktop_items_come_in_transcript_order() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    assert_eq!(
        kinds(parser.items()),
        [
            "prompt",
            "plan_update",
            "tool_call",
            "plan_update",
            "tool_call",
            "plan_update",
            "text",
            "recap",
            "prompt",
            "question",
            "tool_call",
            "prompt",
            "text",
            "prompt",
            "tool_call",
            "task_result",
            "text",
            "compaction",
            "slash_command",
        ]
    );
}

#[test]
fn unknown_and_malformed_lines_are_counted_not_fatal() {
    let parser = parse(CLI, TranscriptKind::Session);
    let stats = parser.stats();
    assert_eq!(stats.unknown.get("future-kind"), Some(&1));
    assert_eq!(stats.unknown.get("user:tag:future-harness-tag"), Some(&1));
    assert_eq!(stats.unknown_total(), 2);
    assert_eq!(stats.malformed, 1);
    assert_eq!(stats.lines, 60);
    for kind in [
        "session-owner",
        "attachment:credential_org",
        "system:stop_hook_summary",
        "system:turn_duration",
        "user:meta",
        "user:repeats-compact-summary",
        "last-prompt",
        "api-request",
    ] {
        assert!(
            stats.skipped.contains_key(kind),
            "{kind} counted as skipped"
        );
    }
    // A line after them is still read.
    let mut parser = parse(CLI, TranscriptKind::Session);
    let before = parser.items().len();
    parser.push_line(super::prompt_line("after", "still read").as_bytes());
    assert_eq!(parser.items().len(), before + 1);
}

#[test]
fn desktop_has_no_unknown_lines() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    assert_eq!(parser.stats().unknown_total(), 0);
    assert_eq!(parser.stats().malformed, 0);
    assert_eq!(parser.stats().skipped.get("relocated"), Some(&1));
}

#[test]
fn tool_results_join_their_calls_with_who_decided() {
    let parser = parse(CLI, TranscriptKind::Session);
    let calls = calls(parser.items());
    let read = calls[0];
    assert_eq!(read.name, "Read");
    assert_eq!(read.status, ToolStatus::Succeeded);
    assert_eq!(
        read.output.as_deref(),
        Some("1\tapple banana cherry MARKER-OUTPUT")
    );
    assert_eq!(
        read.decision,
        Some(Decision {
            allowed: true,
            by: DecidedBy::Config
        })
    );
    assert!(read.duration_ms.is_some());

    let failed = calls[1];
    assert_eq!(failed.status, ToolStatus::Failed);
    assert_eq!(failed.output.as_deref(), Some("Exit code 1"));
    assert_eq!(
        failed.decision,
        Some(Decision {
            allowed: true,
            by: DecidedBy::User
        })
    );

    let denied = calls[2];
    assert_eq!(denied.status, ToolStatus::Denied);
    assert_eq!(
        denied.decision,
        Some(Decision {
            allowed: false,
            by: DecidedBy::Hook
        })
    );
}

#[test]
fn a_call_the_user_rejected_is_denied_by_the_user() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    let bash = calls(parser.items())
        .into_iter()
        .find(|call| call.name == "Bash")
        .expect("the Bash call");
    assert_eq!(bash.status, ToolStatus::Denied);
    assert_eq!(
        bash.decision,
        Some(Decision {
            allowed: false,
            by: DecidedBy::User
        })
    );
    let edit = calls(parser.items())
        .into_iter()
        .find(|call| call.name == "Edit")
        .expect("the Edit call");
    assert_eq!(
        edit.decision.map(|decision| decision.by),
        Some(DecidedBy::Hook)
    );
}

#[test]
fn markdown_and_markup_stay_text() {
    let parser = parse(CLI, TranscriptKind::Session);
    let texts = bodies(parser.items(), |body| match body {
        ItemBody::Text(text) => Some(text),
        _ => None,
    });
    assert!(
        texts.iter().any(|text| text.text
            == "Replaced **apple** with pear. <script>alert(1)</script> MARKER-REPLY")
    );
}

#[test]
fn an_inbox_message_is_a_prompt_with_its_raw_text() {
    let parser = parse(CLI, TranscriptKind::Session);
    let inbox: Vec<_> = parser
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Prompt(prompt) => match &prompt.author {
                PromptAuthor::Inbox(inbox) => Some((prompt, inbox)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(inbox.len(), 2);
    let (idle, meta) = inbox[0];
    assert_eq!(
        idle.text,
        "Probe message: reply with the single word received."
    );
    assert!(!idle.mid_turn);
    assert_eq!(meta.sent_at_ms, Some(1_796_292_000_000));
    assert!(!meta.sent_from_nakama);
    let (busy, _) = inbox[1];
    assert_eq!(
        busy.text,
        "Probe message: when you are done, also say busy-received."
    );
    assert!(busy.mid_turn);
}

/// One question [`Sent`] was asked: session, text, sent at, written at.
type Asked = (Option<String>, String, Option<i64>, Option<i64>);

/// Records what it was asked, and claims one text.
#[derive(Default)]
struct Sent {
    asked: Mutex<Vec<Asked>>,
}

impl SentMessages for Sent {
    fn sent_by_nakama(&self, message: &InboxMessage<'_>) -> bool {
        self.asked.lock().unwrap().push((
            message.session_id.map(str::to_owned),
            message.text.to_owned(),
            message.sent_at_ms,
            message.written_at_ms,
        ));
        message.text.starts_with("Probe message: reply")
    }
}

#[test]
fn rpl_4_decides_which_inbox_messages_nakama_sent() {
    let sent = Arc::new(Sent::default());
    let mut parser = Parser::new(TranscriptKind::Session).with_sent_messages(sent.clone());
    parser.push_all(CLI.as_bytes());
    let marks: Vec<bool> = parser
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Prompt(prompt) => match &prompt.author {
                PromptAuthor::Inbox(inbox) => Some(inbox.sent_from_nakama),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(marks, [true, false]);
    let asked = sent.asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "only inbox messages are asked about");
    let (session, text, sent_at, written) = &asked[0];
    assert_eq!(
        session.as_deref(),
        Some("00000000-0000-4000-8000-0000000000c1")
    );
    assert_eq!(text, "Probe message: reply with the single word received.");
    assert_eq!(*sent_at, Some(1_796_292_000_000));
    assert!(written.is_some());
}

#[test]
fn a_real_peer_message_is_its_own_item_with_the_sender() {
    let parser = parse(CLI, TranscriptKind::Session);
    let peers = bodies(parser.items(), |body| match body {
        ItemBody::PeerMessage(peer) => Some(peer),
        _ => None,
    });
    assert_eq!(peers.len(), 1);
    let peer = peers[0];
    assert_eq!(peer.text, "Please reply with the word peer-received.");
    assert_eq!(peer.sender.as_deref(), Some("play-cli-07"));
    assert_eq!(
        peer.reply_address.as_deref(),
        Some("uds:/tmp/cc-socks/1003.sock")
    );
    assert_eq!(peer.sender_mode.as_deref(), Some("prompting"));
}

#[test]
fn an_envelope_without_origin_fields_still_names_the_sender() {
    let line = serde_json::json!({
        "type": "user",
        "uuid": "u1",
        "isMeta": true,
        "origin": {"kind": "peer"},
        "message": {"content": "Another Claude session sent a message:\n<cross-session-message from=\"uds:/tmp/x/1.sock\" from-name=\"a &amp; b\" from-mode=\"prompting\">\nhi\nthere\n</cross-session-message>\n\nThis came from another Claude session, and more."},
    });
    let mut parser = Parser::default();
    parser.push_line(line.to_string().as_bytes());
    let ItemBody::PeerMessage(peer) = &parser.items()[0].body else {
        panic!("a peer message");
    };
    assert_eq!(peer.text, "hi\nthere");
    assert_eq!(peer.sender.as_deref(), Some("a & b"));
    assert_eq!(peer.reply_address.as_deref(), Some("uds:/tmp/x/1.sock"));
}

#[test]
fn task_notifications_are_named_by_the_call_that_launched_them() {
    let parser = parse(CLI, TranscriptKind::Session);
    let tasks = bodies(parser.items(), |body| match body {
        ItemBody::TaskResult(task) => Some(task),
        _ => None,
    });
    assert_eq!(tasks.len(), 2);
    let agent = tasks[0];
    assert_eq!(agent.task, TaskKind::Subagent);
    assert_eq!(agent.task_id, "a0000000000000001");
    assert_eq!(agent.tool_use_id.as_deref(), Some("toolu_c06"));
    assert_eq!(agent.label.as_deref(), Some("List files in folder"));
    assert_eq!(agent.status.as_deref(), Some("completed"));
    assert_eq!(agent.summary.as_deref(), Some("Agent finished"));
    assert_eq!(
        agent.result.as_deref(),
        Some("The folder holds notes.txt and readme.md.")
    );
    let usage = agent.usage.expect("the sub-agent's usage");
    assert_eq!(
        (usage.tokens, usage.tool_uses, usage.duration_ms),
        (Some(38650), Some(1), Some(5357))
    );

    let command = tasks[1];
    assert_eq!(command.task, TaskKind::Command);
    assert_eq!(command.task_id, "bgtask001");
    assert_eq!(command.label.as_deref(), Some("Ping the local host"));
    assert_eq!(command.result, None);
    assert_eq!(command.usage, None);

    let agent_call = calls(parser.items())
        .into_iter()
        .find(|call| call.name == "Agent")
        .expect("the Agent call");
    let launch = agent_call.subagent.as_ref().expect("its sub-agent");
    assert_eq!(launch.agent_id, "a0000000000000001");
    assert!(launch.background);
    let ping = calls(parser.items())
        .into_iter()
        .find(|call| call.background_task_id.is_some())
        .expect("the background command");
    assert_eq!(ping.background_task_id.as_deref(), Some("bgtask001"));
}

#[test]
fn a_notification_with_no_matching_call_is_a_background_task() {
    let line = serde_json::json!({
        "type": "user",
        "uuid": "u1",
        "origin": {"kind": "task-notification"},
        "message": {"content": "<task-notification>\n<task-id>gone</task-id>\n<status>failed</status>\n</task-notification>"},
    });
    let mut parser = Parser::default();
    parser.push_line(line.to_string().as_bytes());
    let ItemBody::TaskResult(task) = &parser.items()[0].body else {
        panic!("a task result");
    };
    assert_eq!(task.task, TaskKind::Unknown);
    assert_eq!(task.label, None);
    assert_eq!(task.status.as_deref(), Some("failed"));
}

#[test]
fn questions_end_answered_skipped_or_declined() {
    let cli = parse(CLI, TranscriptKind::Session);
    let questions = bodies(cli.items(), |body| match body {
        ItemBody::Question(question) => Some(question),
        _ => None,
    });
    assert_eq!(
        questions[0].questions[0].question,
        "Which color do you prefer?"
    );
    assert_eq!(questions[0].questions[0].options, ["Red", "Green", "Blue"]);
    assert_eq!(
        questions[0].outcome,
        QuestionOutcome::Answered {
            answers: vec![Answer {
                question: "Which color do you prefer?".to_owned(),
                answer: Some("Blue".to_owned()),
            }]
        }
    );
    assert_eq!(questions[1].outcome, QuestionOutcome::Declined);

    let desktop = parse(DESKTOP, TranscriptKind::Session);
    let skipped = bodies(desktop.items(), |body| match body {
        ItemBody::Question(question) => Some(question),
        _ => None,
    });
    assert_eq!(skipped[0].outcome, QuestionOutcome::Skipped);
}

#[test]
fn an_open_question_is_pending() {
    let line = serde_json::json!({
        "type": "assistant",
        "uuid": "a1",
        "message": {"id": "m1", "content": [{"type": "tool_use", "id": "t1", "name": "AskUserQuestion",
            "input": {"questions": [{"question": "Q?", "options": [{"label": "A"}], "multiSelect": true}]}}]},
    });
    let mut parser = Parser::default();
    parser.push_line(line.to_string().as_bytes());
    let ItemBody::Question(question) = &parser.items()[0].body else {
        panic!("a question");
    };
    assert_eq!(question.outcome, QuestionOutcome::Pending);
    assert!(question.questions[0].multi_select);
}

#[test]
fn desktop_plan_calls_track_the_plan() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    let updates = bodies(parser.items(), |body| match body {
        ItemBody::PlanUpdate(update) => Some(update),
        _ => None,
    });
    let statuses = |index: usize| -> Vec<PlanStepStatus> {
        updates[index]
            .plan
            .steps
            .iter()
            .map(|step| step.status)
            .collect()
    };
    assert_eq!(updates[0].edit, PlanEdit::Replace);
    assert_eq!(updates[0].plan.steps[0].content, "Read notes.txt");
    assert_eq!(
        statuses(0),
        [PlanStepStatus::InProgress, PlanStepStatus::Pending]
    );
    assert_eq!(
        updates[1].edit,
        PlanEdit::Progress(PlanChange {
            advance: true,
            ..PlanChange::default()
        })
    );
    assert_eq!(
        statuses(1),
        [PlanStepStatus::Completed, PlanStepStatus::InProgress]
    );
    assert_eq!(
        statuses(2),
        [PlanStepStatus::Completed, PlanStepStatus::Completed]
    );
    assert_eq!(updates[2].plan.progress(), (2, 2));
}

#[test]
fn wrap_up_is_a_recap_not_a_tool_call() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    assert!(
        calls(parser.items())
            .iter()
            .all(|call| !call.name.starts_with("mcp__ccd_turn__"))
    );
    let recaps = bodies(parser.items(), |body| match body {
        ItemBody::Recap(recap) => Some(recap),
        _ => None,
    });
    assert_eq!(recaps[0].recap, "In notes.txt, apple is now pear.");
    assert_eq!(recaps[0].ask, None);
}

#[test]
fn compaction_joins_its_summary_and_commands_their_output() {
    let parser = parse(CLI, TranscriptKind::Session);
    let compactions = bodies(parser.items(), |body| match body {
        ItemBody::Compaction(compaction) => Some(compaction),
        _ => None,
    });
    assert_eq!(compactions.len(), 1);
    assert_eq!(compactions[0].trigger.as_deref(), Some("manual"));
    assert_eq!(compactions[0].pre_tokens, Some(60767));
    assert_eq!(compactions[0].post_tokens, Some(10969));
    assert!(
        compactions[0]
            .summary
            .as_deref()
            .is_some_and(|summary| summary.contains("replaced apple with pear"))
    );

    let commands = bodies(parser.items(), |body| match body {
        ItemBody::SlashCommand(command) => Some(command),
        _ => None,
    });
    assert_eq!(commands[0].name.as_deref(), Some("/compact"));
    assert_eq!(commands[0].args, None);
    assert_eq!(
        commands[0].output.as_deref(),
        Some("Compacted (ctrl+o to see full summary)")
    );
    assert_eq!(commands[1].name.as_deref(), Some("/rename"));
    assert_eq!(commands[1].args.as_deref(), Some("example-target"));
    assert_eq!(
        commands[1].output.as_deref(),
        Some("Session renamed to: example-target")
    );
}

#[test]
fn conversation_facts_come_from_title_mode_and_queue_lines() {
    let parser = parse(CLI, TranscriptKind::Session);
    let meta = parser.meta();
    assert_eq!(meta.title.as_deref(), Some("Example terminal session"));
    assert_eq!(
        meta.generated_title.as_deref(),
        Some("Replace a word in notes")
    );
    assert_eq!(meta.permission_mode.as_deref(), Some("default"));
    assert!(meta.queued.is_empty(), "every queued prompt was taken");

    let mut parser = Parser::default();
    for line in [
        serde_json::json!({"type": "queue-operation", "operation": "enqueue", "content": "first"}),
        serde_json::json!({"type": "queue-operation", "operation": "enqueue", "content": "second"}),
        serde_json::json!({"type": "queue-operation", "operation": "remove", "content": "second"}),
    ] {
        parser.push_line(line.to_string().as_bytes());
    }
    let queued: Vec<&str> = parser
        .meta()
        .queued
        .iter()
        .map(|q| q.text.as_str())
        .collect();
    assert_eq!(queued, ["first"]);
}

#[test]
fn usage_is_counted_once_per_response() {
    let parser = parse(CLI, TranscriptKind::Session);
    let usage = parser.usage();
    let ids: Vec<&str> = usage.iter().map(|u| u.message_id.as_str()).collect();
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(ids, unique);
    assert_eq!(ids.len(), 13, "one per response, msg_c01 to msg_c13");
    assert_eq!(usage[0].message_id, "msg_c01");
    assert_eq!(usage[0].model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(usage[0].usage.cache_read_input_tokens, 53932);
    assert_eq!(usage[0].usage.cache_creation_5m_tokens, 361);
    assert_eq!(usage[0].usage.service_tier.as_deref(), Some("standard"));

    let desktop = parse(DESKTOP, TranscriptKind::Session);
    assert_eq!(desktop.usage().len(), 10, "msg_d01 is written as two lines");
}

#[test]
fn a_subagent_transcript_reads_with_its_parent_as_author() {
    let parser = parse(DESKTOP_SUBAGENT, TranscriptKind::Subagent);
    assert_eq!(kinds(parser.items()), ["prompt", "tool_call", "text"]);
    let ItemBody::Prompt(prompt) = &parser.items()[0].body else {
        panic!("a prompt");
    };
    assert_eq!(prompt.author, PromptAuthor::ParentAgent);
    assert_eq!(calls(parser.items())[0].status, ToolStatus::Succeeded);

    let as_session = parse(DESKTOP_SUBAGENT, TranscriptKind::Session);
    assert!(
        as_session.items().is_empty(),
        "sub-agent lines are not the session's"
    );
    assert_eq!(as_session.stats().skipped.get("user:sidechain"), Some(&2));
}

/// The probe's samples hold one line of every kind CNV-P1 saw, from both launchers.
#[test]
fn every_kind_the_probe_saw_is_known() {
    for name in ["cli", "desktop"] {
        let path = format!(
            "{}/../../docs/probes/fixtures/cnv-p1/{name}-transcript-lines.jsonl",
            env!("CARGO_MANIFEST_DIR")
        );
        let samples = std::fs::read_to_string(&path).expect("the probe's samples");
        let main = samples.lines().filter(|l| !l.contains("(sub-agent file)"));
        let sub = samples.lines().filter(|l| l.contains("(sub-agent file)"));
        for (lines, kind) in [
            (main.collect::<Vec<_>>(), TranscriptKind::Session),
            (sub.collect::<Vec<_>>(), TranscriptKind::Subagent),
        ] {
            let mut parser = Parser::new(kind);
            for sample in lines {
                let sample: serde_json::Value = serde_json::from_str(sample).unwrap();
                if let Some(line) = sample.get("line") {
                    parser.push_line(line.to_string().as_bytes());
                }
            }
            assert_eq!(
                parser.stats().unknown,
                BTreeMap::default(),
                "{name} {kind:?}"
            );
            assert_eq!(parser.stats().malformed, 0);
            assert!(!parser.items().is_empty());
        }
    }
}

#[test]
fn account_ids_never_reach_an_item() {
    let parser = parse(CLI, TranscriptKind::Session);
    let everything = serde_json::to_string(&(
        parser.items(),
        parser.meta(),
        parser.stats(),
        parser.usage(),
    ))
    .unwrap();
    // `session-owner`'s account and organization, which `credential_org` and the compaction's
    // metadata repeat.
    for id in [
        "00000000-0000-4000-9000-000000000109",
        "00000000-0000-4000-9000-000000000074",
    ] {
        assert!(CLI.contains(id), "the fixture holds {id}");
        assert!(!everything.contains(id), "{id} leaked");
    }
}

#[test]
fn items_serialize_by_kind_for_the_ui() {
    let parser = parse(DESKTOP, TranscriptKind::Session);
    let json = serde_json::to_value(&parser.items()[1]).unwrap();
    assert_eq!(json["kind"], "plan_update");
    assert_eq!(json["edit"]["type"], "replace");
    assert_eq!(json["plan"]["steps"][0]["status"], "in_progress");
    let json = serde_json::to_value(&parser.items()[0]).unwrap();
    assert_eq!(json["kind"], "prompt");
    assert_eq!(json["author"]["type"], "human");
    assert!(json["at_ms"].is_i64());
}

#[test]
fn shell_mode_lines_are_one_command_with_its_output() {
    let parser = parse(CLI, TranscriptKind::Session);
    let shells = bodies(parser.items(), |body| match body {
        ItemBody::ShellCommand(shell) => Some(shell),
        _ => None,
    });
    assert_eq!(shells.len(), 1);
    assert_eq!(shells[0].command.as_deref(), Some("ls"));
    assert_eq!(shells[0].output.as_deref(), Some("notes.txt\nreadme.md"));
    assert_eq!(shells[0].error, None);
}

#[test]
fn a_prompt_repeated_after_compaction_is_not_a_new_prompt() {
    let parser = parse(CLI, TranscriptKind::Session);
    let asked = bodies(parser.items(), |body| match body {
        ItemBody::Prompt(prompt) if prompt.text == "Ask me which color I prefer." => Some(prompt),
        _ => None,
    });
    assert_eq!(asked.len(), 1, "only the prompt the user typed");
    assert_eq!(
        parser.stats().skipped.get("user:repeats-compact-summary"),
        Some(&1)
    );
}

/// Shell-mode lines are read before their origin, so a human origin does not make them prompts. A
/// line that is one unknown tag is unknown, unless its origin says a person typed it.
#[test]
fn tagged_harness_lines_are_not_prompts() {
    let line = |content: &str, origin: Option<&str>| {
        let mut line = serde_json::json!({
            "type": "user", "uuid": "u1", "timestamp": "2026-12-03T10:00:00.000Z",
            "message": {"role": "user", "content": content},
        });
        if let Some(kind) = origin {
            line["origin"] = serde_json::json!({ "kind": kind });
        }
        line.to_string()
    };
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(line("<bash-input>pwd</bash-input>", Some("human")).as_bytes());
    parser.push_line(
        line(
            "<bash-stdout></bash-stdout><bash-stderr>no such dir</bash-stderr>",
            Some("human"),
        )
        .as_bytes(),
    );
    parser.push_line(line("<another-tag>new</another-tag>", None).as_bytes());
    assert_eq!(kinds(parser.items()), ["shell_command"]);
    let ItemBody::ShellCommand(shell) = &parser.items()[0].body else {
        panic!("a shell command");
    };
    assert_eq!(shell.command.as_deref(), Some("pwd"));
    assert_eq!(shell.output, None);
    assert_eq!(shell.error.as_deref(), Some("no such dir"));
    assert_eq!(parser.stats().unknown.get("user:tag:another-tag"), Some(&1));

    parser.push_line(line("<b>typed</b>", Some("human")).as_bytes());
    assert_eq!(kinds(parser.items()), ["shell_command", "prompt"]);
}

#[test]
fn a_remove_that_matches_nothing_waiting_changes_nothing() {
    let queue = |operation: &str, content: &str| {
        serde_json::json!({
            "type": "queue-operation", "operation": operation, "content": content,
            "timestamp": "2026-12-03T10:00:00.000Z", "sessionId": "s1",
        })
        .to_string()
    };
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(queue("remove", "never queued").as_bytes());
    assert!(parser.meta().queued.is_empty());
    parser.push_line(queue("enqueue", "first").as_bytes());
    parser.push_line(queue("enqueue", "second").as_bytes());
    parser.push_line(queue("remove", "not waiting").as_bytes());
    let waiting: Vec<&str> = parser
        .meta()
        .queued
        .iter()
        .map(|q| q.text.as_str())
        .collect();
    assert_eq!(waiting, ["first", "second"]);
    parser.push_line(queue("remove", "second").as_bytes());
    assert_eq!(parser.meta().queued.len(), 1);
    assert_eq!(parser.stats().unknown_total(), 0);
}

#[test]
fn long_tool_inputs_are_cut_and_say_so() {
    let content = "é".repeat(MAX_INPUT_CHARS + 10);
    let line = serde_json::json!({
        "type": "assistant", "uuid": "a1", "timestamp": "2026-12-03T10:00:00.000Z",
        "message": {"id": "msg_1", "content": [{"type": "tool_use", "id": "t1", "name": "Write",
            "input": {"file_path": "/work/example/a.txt", "content": content}}]},
    })
    .to_string();
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(line.as_bytes());
    let call = calls(parser.items())[0];
    assert!(call.input_truncated);
    assert_eq!(call.input["file_path"], "/work/example/a.txt");
    assert_eq!(
        call.input["content"].as_str().unwrap().chars().count(),
        MAX_INPUT_CHARS
    );
    let short = calls(parse(CLI, TranscriptKind::Session).items())
        .iter()
        .all(|call| !call.input_truncated);
    assert!(short, "short inputs stay whole");
}

#[test]
fn an_inbox_message_quoting_the_closing_paragraph_keeps_it() {
    let quoted = "Forward this:\n\nThis came from another Claude session, it said.";
    let content = format!(
        "Another Claude session sent a message:\n{quoted}\n\nThis came from another Claude session — not typed by your user."
    );
    let line = serde_json::json!({
        "type": "user", "uuid": "u1", "timestamp": "2026-12-03T10:00:00.000Z", "isMeta": true,
        "message": {"role": "user", "content": content},
        "origin": {"kind": "peer", "from": "unknown"},
    })
    .to_string();
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(line.as_bytes());
    let ItemBody::Prompt(prompt) = &parser.items()[0].body else {
        panic!("a prompt");
    };
    assert_eq!(prompt.text, quoted);
}

#[test]
fn a_line_too_long_to_read_is_counted() {
    let mut parser = parse(DESKTOP, TranscriptKind::Session);
    let lines = parser.stats().lines;
    parser.push_oversized();
    assert_eq!(parser.stats().oversized, 1);
    assert_eq!(parser.stats().lines, lines + 1);
}

/// A sub-agent's prompt has no origin, and is often one element (`<task>…</task>`).
#[test]
fn a_subagent_prompt_in_one_element_is_still_a_prompt() {
    let line = serde_json::json!({
        "type": "user", "uuid": "u1", "timestamp": "2026-12-03T10:00:00.000Z", "isSidechain": true,
        "message": {"role": "user", "content": "<task>\nFind the failing test and fix it.\n</task>"},
    })
    .to_string();
    let mut parser = Parser::new(TranscriptKind::Subagent);
    parser.push_line(line.as_bytes());
    assert_eq!(kinds(parser.items()), ["prompt"]);
    let ItemBody::Prompt(prompt) = &parser.items()[0].body else {
        panic!("a prompt");
    };
    assert_eq!(prompt.author, PromptAuthor::ParentAgent);
    assert_eq!(parser.stats().unknown_total(), 0);
}

/// A harness line repeated after a compaction is not shown twice.
#[test]
fn a_repeated_harness_line_is_skipped() {
    let line = |content: &str, repeated: bool| {
        serde_json::json!({
            "type": "user", "uuid": "u1", "timestamp": "2026-12-03T10:00:00.000Z",
            "message": {"role": "user", "content": content},
            "origin": {"kind": "human"}, "repeatsCompactSummary": repeated,
        })
        .to_string()
    };
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(line("<bash-input>ls</bash-input>", false).as_bytes());
    parser.push_line(line("<bash-input>ls</bash-input>", true).as_bytes());
    parser.push_line(
        line(
            "<command-name>/model</command-name>\n<command-args></command-args>",
            true,
        )
        .as_bytes(),
    );
    assert_eq!(kinds(parser.items()), ["shell_command"]);
    assert_eq!(
        parser.stats().skipped.get("user:repeats-compact-summary"),
        Some(&2)
    );
}

/// A Desktop tool call line for the plan tests.
fn desktop_call(uuid: &str, name: &str, input: &serde_json::Value) -> String {
    desktop_call_at(uuid, name, input, "2026-12-04T11:47:00.000Z")
}

/// [`desktop_call`] written at `timestamp`.
fn desktop_call_at(uuid: &str, name: &str, input: &serde_json::Value, timestamp: &str) -> String {
    serde_json::json!({
        "type": "assistant",
        "uuid": uuid,
        "timestamp": timestamp,
        "message": {
            "id": format!("msg-{uuid}"),
            "content": [{"type": "tool_use", "id": format!("call-{uuid}"), "name": name,
                         "input": input}],
        },
    })
    .to_string()
}

fn plan_items(count: usize, in_progress: usize) -> serde_json::Value {
    (1..=count)
        .map(|step| {
            let status = match step.cmp(&in_progress) {
                std::cmp::Ordering::Less => "completed",
                std::cmp::Ordering::Equal => "in_progress",
                std::cmp::Ordering::Greater => "pending",
            };
            serde_json::json!({"content": format!("Step {step} of {count}"), "status": status})
        })
        .collect()
}

/// The conversation's plan is the newest `update_plan` with the progress since, across
/// compactions, `scope` fields and partial updates; a `wrap_up` completes the step in progress.
/// The details rail shows it, so a plan whose hooks never reached Nakama is still current.
#[test]
fn the_conversation_meta_carries_the_newest_plan() {
    let steps = |parser: &Parser| -> Vec<PlanStepStatus> {
        let plan = parser.meta().plan.as_ref().expect("a plan");
        plan.steps.iter().map(|step| step.status).collect()
    };
    let mut parser = Parser::new(TranscriptKind::Session);
    assert_eq!(parser.meta().plan, None);
    let old = serde_json::json!({"items": plan_items(7, 2), "scope": "continuation"});
    parser.push_line(desktop_call("u1", UPDATE_PLAN, &old).as_bytes());
    assert_eq!(steps(&parser).len(), 7);
    parser.push_line(
        serde_json::json!({
            "type": "system", "subtype": "compact_boundary", "uuid": "u2",
            "timestamp": "2026-12-04T11:00:00.000Z",
            "compactMetadata": {"trigger": "auto", "preTokens": 452_000},
        })
        .to_string()
        .as_bytes(),
    );
    let new = serde_json::json!({"items": plan_items(3, 1), "scope": "continuation"});
    parser.push_line(desktop_call("u3", UPDATE_PLAN, &new).as_bytes());
    let _ = parser.take_changes();
    parser.push_line(
        desktop_call(
            "u4",
            UPDATE_PLAN,
            &serde_json::json!({"done": [1, 2], "start": 3}),
        )
        .as_bytes(),
    );
    assert_eq!(
        steps(&parser),
        [
            PlanStepStatus::Completed,
            PlanStepStatus::Completed,
            PlanStepStatus::InProgress
        ]
    );
    assert!(parser.take_changes().meta.is_some(), "the change is sent");
    parser
        .push_line(desktop_call("u5", WRAP_UP, &serde_json::json!({"recap": "Done."})).as_bytes());
    assert_eq!(steps(&parser), [PlanStepStatus::Completed; 3]);
    assert!(parser.take_changes().meta.is_some(), "the wrap-up is sent");
    // A wrap-up that changes nothing sends nothing.
    parser
        .push_line(desktop_call("u6", WRAP_UP, &serde_json::json!({"recap": "Again."})).as_bytes());
    assert!(parser.take_changes().meta.is_none());
}

/// The plan says when it last changed, so the details rail can prefer the hooks' plan when that is
/// newer. A `wrap_up` before any plan says nothing; an `update_plan` with no items clears it.
#[test]
fn the_conversation_plan_says_when_it_changed_and_when_it_was_cleared() {
    let ms = |timestamp: &str| crate::transcript::text::timestamp_ms(timestamp);
    let mut parser = Parser::new(TranscriptKind::Session);
    parser.push_line(
        desktop_call_at(
            "u1",
            WRAP_UP,
            &serde_json::json!({"recap": "Nothing planned."}),
            "2026-12-04T11:40:00.000Z",
        )
        .as_bytes(),
    );
    assert_eq!(parser.meta().plan, None);
    assert_eq!(parser.meta().plan_at_ms, None);

    let planned = "2026-12-04T11:47:00.000Z";
    parser.push_line(
        desktop_call_at(
            "u2",
            UPDATE_PLAN,
            &serde_json::json!({"items": plan_items(3, 1)}),
            planned,
        )
        .as_bytes(),
    );
    assert_eq!(parser.meta().plan_at_ms, ms(planned));
    let _ = parser.take_changes();

    let cleared = "2026-12-04T12:05:00.000Z";
    parser.push_line(
        desktop_call_at(
            "u3",
            UPDATE_PLAN,
            &serde_json::json!({"items": []}),
            cleared,
        )
        .as_bytes(),
    );
    let meta = parser.take_changes().meta.expect("the clearing is sent");
    assert_eq!(meta.plan.map(|plan| plan.steps.len()), Some(0));
    assert_eq!(meta.plan_at_ms, ms(cleared));
}
