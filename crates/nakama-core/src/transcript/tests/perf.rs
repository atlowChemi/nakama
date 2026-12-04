//! PRD 08 AC-3, parse-time part: a 50,000-line transcript opens in under 2 seconds.
//!
//! A shared CI runner can be several times slower than a laptop, in a debug build with other
//! tests running beside it. So the 2 seconds stretch with the machine: the same lines are parsed
//! as plain JSON values first, the least any reader of them costs here, and opening may take up
//! to [`TIMES_PLAIN_JSON`] times that when it is more than 2 seconds.

use std::fs;
use std::time::{Duration, Instant};

use crate::transcript::{Conversation, EventBody, MAX_INPUT_CHARS, TranscriptSource};

const LINES: usize = 50_000;
/// One cycle in this many carries large lines: a 200 KB `Write`, a 100 KB image in a tool result
/// and a 300 KB `api-request-blob`.
const LARGE_EVERY: usize = 5_000;
/// How many times plain JSON parsing of the same lines opening may take. On a laptop opening
/// costs about 1.1 times that in a debug build, and less in a release one.
const TIMES_PLAIN_JSON: u32 = 3;
/// PRD 08 AC-3's bound.
const BUDGET: Duration = Duration::from_secs(2);

/// How long parsing each line of `text` as a plain JSON value takes, and nothing else.
fn plain_json(text: &str) -> Duration {
    let start = Instant::now();
    for line in text.lines() {
        std::hint::black_box(serde_json::from_str::<serde_json::Value>(line).unwrap());
    }
    start.elapsed()
}

/// A transcript of `LINES` lines shaped like a real session's: prompts, multi-line responses with
/// usage, tool calls with their results, the bookkeeping lines the view skips, and now and then
/// the large lines a real session has.
fn generated() -> String {
    let mut out = String::with_capacity(LINES * 1_400);
    let written = "fn main() {}\\n".repeat(200 * 1024 / 14);
    let image = "iVBORw0KGgo".repeat(100 * 1024 / 11);
    let blob = "context ".repeat(300 * 1024 / 8);
    let usage = r#"{"input_tokens":2,"cache_creation_input_tokens":270,"cache_read_input_tokens":53662,"output_tokens":126,"output_tokens_details":{"thinking_tokens":0},"server_tool_use":{"web_search_requests":0,"web_fetch_requests":0},"service_tier":"standard","cache_creation":{"ephemeral_1h_input_tokens":0,"ephemeral_5m_input_tokens":270},"inference_geo":"global","speed":"standard"}"#;
    let common = r#""isSidechain":false,"userType":"external","entrypoint":"cli","cwd":"/work/example","sessionId":"00000000-0000-4000-8000-000000000001","version":"2.1.332","gitBranch":"main""#;
    let mut n = 0;
    while n < LINES {
        let ts = format!("2026-12-03T10:{:02}:{:02}.000Z", (n / 60) % 60, n % 60);
        let large = n % LARGE_EVERY < 8;
        let line = match n % 8 {
            3 if large => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"assistant","message":{{"model":"claude-opus-5-5","id":"msg_{m}","type":"message","role":"assistant","content":[{{"type":"tool_use","id":"toolu_{n}","name":"Write","input":{{"file_path":"/work/example/src/main_{n}.rs","content":"{written}"}}}}],"stop_reason":"tool_use","usage":{usage}}},"requestId":"req_{m}","uuid":"u{n}","timestamp":"{ts}"}}"#,
                p = n - 1,
                m = n - 2
            ),
            4 if large => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"user","message":{{"role":"user","content":[{{"tool_use_id":"toolu_{p}","type":"tool_result","content":[{{"type":"text","text":"Wrote the file; here is the screenshot."}},{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{image}"}}}}],"is_error":false}}]}},"uuid":"u{n}","timestamp":"{ts}","sourceToolAssistantUUID":"u{p}","permissionDecision":{{"decision":"accept","source":"config"}}}}"#,
                p = n - 1
            ),
            6 if large => format!(
                r#"{{"type":"api-request-blob","sessionId":"00000000-0000-4000-8000-000000000001","hash":"h{n}","message":{{"role":"user","content":[{{"type":"text","text":"{blob}"}}]}}}}"#
            ),
            0 => format!(
                r#"{{"parentUuid":null,{common},"type":"user","message":{{"role":"user","content":"Please look at file {n} and fix the failing test in it, then run the suite again."}},"uuid":"u{n}","timestamp":"{ts}","permissionMode":"default","origin":{{"kind":"human"}},"promptSource":"typed"}}"#
            ),
            1 => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"assistant","message":{{"model":"claude-opus-5-5","id":"msg_{n}","type":"message","role":"assistant","content":[{{"type":"thinking","thinking":"The test fails because the fixture moved; check the path first.","signature":"sig"}}],"stop_reason":null,"usage":{usage}}},"requestId":"req_{n}","uuid":"u{n}","timestamp":"{ts}"}}"#,
                p = n - 1
            ),
            2 => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"assistant","message":{{"model":"claude-opus-5-5","id":"msg_{m}","type":"message","role":"assistant","content":[{{"type":"text","text":"I'll read the file first, then **fix** the path in `tests/fixture_{n}.rs`."}}],"stop_reason":null,"usage":{usage}}},"requestId":"req_{m}","uuid":"u{n}","timestamp":"{ts}"}}"#,
                p = n - 1,
                m = n - 1
            ),
            3 => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"assistant","message":{{"model":"claude-opus-5-5","id":"msg_{m}","type":"message","role":"assistant","content":[{{"type":"tool_use","id":"toolu_{n}","name":"Bash","input":{{"command":"cargo test -p example fixture_{n}","description":"Run the test"}}}}],"stop_reason":"tool_use","usage":{usage}}},"requestId":"req_{m}","uuid":"u{n}","timestamp":"{ts}"}}"#,
                p = n - 1,
                m = n - 2
            ),
            4 => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"user","message":{{"role":"user","content":[{{"tool_use_id":"toolu_{p}","type":"tool_result","content":"running 1 test\ntest fixture_{n} ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 41 filtered out; finished in 0.02s","is_error":false}}]}},"uuid":"u{n}","timestamp":"{ts}","toolUseResult":{{"stdout":"running 1 test","stderr":"","interrupted":false,"isImage":false,"noOutputExpected":false}},"sourceToolAssistantUUID":"u{p}","permissionDecision":{{"decision":"accept","source":"config"}}}}"#,
                p = n - 1
            ),
            5 => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"attachment","attachment":{{"type":"hook_success","hookName":"PostToolUse","toolUseID":"toolu_{q}","hookEvent":"PostToolUse","content":"","stdout":"","stderr":"","exitCode":0}},"uuid":"u{n}","timestamp":"{ts}"}}"#,
                p = n - 1,
                q = n - 2
            ),
            6 => format!(
                r#"{{"type":"file-history-snapshot","messageId":"u{n}","snapshot":{{"messageId":"u{n}","trackedFileBackups":{{}},"timestamp":"{ts}"}},"isSnapshotUpdate":false}}"#
            ),
            _ => format!(
                r#"{{"parentUuid":"u{p}",{common},"type":"system","subtype":"stop_hook_summary","hookCount":2,"hookErrors":[],"preventedContinuation":false,"stopReason":"","hasOutput":false,"level":"suggestion","timestamp":"{ts}","uuid":"u{n}"}}"#,
                p = n - 1
            ),
        };
        out.push_str(&line);
        out.push('\n');
        n += 1;
    }
    out
}

#[test]
fn fifty_thousand_lines_open_in_under_two_seconds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.jsonl");
    let text = generated();
    fs::write(&path, &text).unwrap();
    let plain = plain_json(&text);
    drop(text);

    let start = Instant::now();
    let mut conversation = Conversation::open(&TranscriptSource::Session { path }, None);
    let mut polls = 0;
    let stats = loop {
        polls += 1;
        let events = conversation.poll();
        if let Some(EventBody::Loaded { stats }) = events.last() {
            break stats.clone();
        }
        assert!(conversation.has_more(), "a poll short of the end says so");
    };
    let took = start.elapsed();

    assert!(polls > 1, "read over several polls, each at most 8 MB");
    assert_eq!(stats.lines, 50_000);
    assert_eq!(stats.unknown_total(), 0);
    assert_eq!(stats.malformed, 0);
    assert_eq!(stats.oversized, 0);
    assert_eq!(stats.skipped.get("api-request-blob"), Some(&10));
    assert_eq!(conversation.items().len(), 50_000 / 8 * 4);
    let writes: Vec<_> = conversation
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            crate::transcript::ItemBody::ToolCall(call) if call.name == "Write" => Some(call),
            _ => None,
        })
        .collect();
    assert_eq!(writes.len(), 10);
    assert!(writes.iter().all(|call| call.input_truncated
        && call.input["content"].as_str().unwrap().chars().count() <= MAX_INPUT_CHARS));
    let budget = BUDGET.max(plain * TIMES_PLAIN_JSON);
    assert!(
        took < budget,
        "50,000 lines took {took:?} to open, over {budget:?} (plain JSON took {plain:?})"
    );
}
