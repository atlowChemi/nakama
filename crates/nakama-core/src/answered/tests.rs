//! HKH-9's tests: when a permission with no reminder is due an answer, what that answer is, and
//! the answering thread with a fake clock.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nakama_schema::{
    AttentionRequest, AttentionRequested, EventBody, ReportingTool, SCHEMA_VERSION, SessionEvent,
    SessionKey, Source, Timestamp, ToolFinished, ToolStarted, TurnStarted,
};

use super::{Closed, Due, GRACE, Jobs, Reminders, answers, due, schedule, spawn};
use crate::reducer::{SessionState, Status, replay};

const S: u64 = 1_000_000;
/// The session's first hook, in microseconds since 1970.
const START: u64 = 1_800_000_000 * S;
const PROMPT: &str = "prompt-1";
const DIGEST: &str = "0123456789abcdef0123456789abcdef";

fn key() -> SessionKey {
    SessionKey {
        source: Source::ClaudeCode,
        id: "session-1".to_owned(),
    }
}

/// An event `micros` after the session's start.
fn at(micros: u64, body: EventBody) -> SessionEvent {
    SessionEvent {
        schema_version: SCHEMA_VERSION,
        id: format!("{micros}-{}", body.kind()),
        timestamp: Timestamp::from_micros(START + micros),
        session: key(),
        tool: ReportingTool::ClaudeCode,
        pid: Some(4242),
        cwd: None,
        project_dir: None,
        host_session_id: None,
        host_title: None,
        parent_session: None,
        inbox_socket: None,
        body,
    }
}

fn time(micros: u64) -> Timestamp {
    Timestamp::from_micros(START + micros)
}

fn prompt() -> EventBody {
    EventBody::TurnStarted(TurnStarted {
        prompt_id: Some(PROMPT.to_owned()),
        ..TurnStarted::default()
    })
}

fn started() -> EventBody {
    EventBody::ToolStarted(ToolStarted {
        tool_use_id: Some("call-1".to_owned()),
        tool_name: "Bash".to_owned(),
        prompt_id: Some(PROMPT.to_owned()),
        input_digest: Some(DIGEST.to_owned()),
        ..ToolStarted::default()
    })
}

fn finished() -> EventBody {
    EventBody::ToolFinished(ToolFinished {
        tool_use_id: Some("call-1".to_owned()),
        tool_name: "Bash".to_owned(),
        ..ToolFinished::default()
    })
}

fn permission_request() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        input_digest: Some(DIGEST.to_owned()),
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: Some("Bash".to_owned()),
            summary: Some("sleep 30".to_owned()),
            message: None,
        })
    })
}

fn reminder() -> EventBody {
    EventBody::AttentionRequested(AttentionRequested {
        prompt_id: Some(PROMPT.to_owned()),
        reminder: true,
        ..AttentionRequested::new(AttentionRequest::Permission {
            tool_name: None,
            summary: None,
            message: Some("Claude needs your permission to use Bash".to_owned()),
        })
    })
}

/// A prompt, and a call asking for permission at 2 s (HKH-P1's timings).
fn asked() -> Vec<SessionEvent> {
    vec![
        at(0, prompt()),
        at(2 * S, started()),
        at(2 * S + 120_000, permission_request()),
    ]
}

fn state(events: &[SessionEvent]) -> SessionState {
    replay(events).unwrap()
}

/// The state after the answers due at `now` are applied.
fn answered(events: &[SessionEvent], now: Timestamp) -> SessionState {
    let mut events = events.to_vec();
    events.extend(answers(&state(&events), now, GRACE));
    state(&events)
}

#[test]
fn an_allowed_long_command_is_needs_you_until_the_grace_then_working() {
    let events = asked();
    let asked_at = time(2 * S + 120_000);
    assert_eq!(due(&state(&events), GRACE), Some(time(10 * S + 120_000)));

    // Before the grace, nothing is due: the session waits.
    let before = answered(&events, time(10 * S + 119_999));
    assert_eq!(before.status(), Status::NeedsYou);

    // At the grace, it is answered: Working while the command runs.
    let answers_due = answers(&state(&events), time(10 * S + 120_000), GRACE);
    assert_eq!(answers_due.len(), 1);
    let answer = &answers_due[0];
    assert_eq!(answer.timestamp, time(10 * S + 120_000));
    assert_eq!(
        answer.id,
        format!(
            "nakama-answered-claude-code-session-1-call-1-{}",
            asked_at.as_micros()
        )
    );
    let EventBody::AttentionResolved(body) = &answer.body else {
        panic!("attention.resolved");
    };
    assert!(body.no_reminder);
    assert_eq!(body.tool_use_id.as_deref(), Some("call-1"));
    let after = answered(&events, time(10 * S + 120_000));
    assert_eq!(after.status(), Status::Working);
    assert_eq!(due(&after, GRACE), None, "nothing more is due");

    // Answering later gives the same event, with the same id: stored once.
    let again = answers(&state(&events), time(30 * S), GRACE);
    assert_eq!(again, answers_due);

    // The command finishes 30 s later.
    let mut done = events;
    done.extend(again);
    done.push(at(32 * S, finished()));
    assert_eq!(state(&done).status(), Status::Working);
}

#[test]
fn a_prompt_still_open_at_six_seconds_stays_needs_you() {
    let mut events = asked();
    events.push(at(8 * S + 150_000, reminder()));
    let state_now = state(&events);
    assert_eq!(due(&state_now, GRACE), None);
    assert!(answers(&state_now, time(60 * S), GRACE).is_empty());
    assert_eq!(answered(&events, time(60 * S)).status(), Status::NeedsYou);
}

#[test]
fn a_late_reminder_reopens_the_prompt_whatever_the_order() {
    // The answer was written before the reminder's event arrived (its helper was slow).
    let mut events = asked();
    events.extend(answers(&state(&events), time(10 * S + 120_000), GRACE));
    events.push(at(8 * S + 150_000, reminder()));
    let forward = state(&events);
    events.reverse();
    let backward = state(&events);
    assert_eq!(forward.status(), Status::NeedsYou);
    assert_eq!(backward.status(), Status::NeedsYou);
    assert_eq!(forward.attentions(), backward.attentions());
}

#[test]
fn a_denied_prompt_is_closed_after_the_grace() {
    // Deny fires no hook: nothing follows the request.
    let state = answered(&asked(), time(11 * S));
    assert_ne!(state.status(), Status::NeedsYou);
}

#[test]
fn a_session_that_is_not_waiting_has_nothing_due() {
    let mut events = asked();
    events.push(at(3 * S, finished()));
    assert_eq!(due(&state(&events), GRACE), None);
    assert_eq!(due(&state(&[at(0, prompt())]), GRACE), None);
}

/// The jobs the answering thread asked for: the sessions, and the time.
type Asked = Vec<(Vec<SessionKey>, Timestamp)>;

/// Records the jobs the answering thread asks for.
#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Asked>>);

impl Jobs for Recorded {
    fn answer(&mut self, keys: Vec<SessionKey>, now: Timestamp) -> Result<Vec<SessionKey>, Closed> {
        self.0.lock().unwrap().push((keys, now));
        Ok(Vec::new())
    }
}

/// Answers nothing the first time, as while prompts are not known to be reminded; records each
/// try.
#[derive(Clone, Default)]
struct DefersOnce(Arc<Mutex<Asked>>);

impl Jobs for DefersOnce {
    fn answer(&mut self, keys: Vec<SessionKey>, now: Timestamp) -> Result<Vec<SessionKey>, Closed> {
        let mut tries = self.0.lock().unwrap();
        let first = tries.is_empty();
        tries.push((keys.clone(), now));
        Ok(if first { keys } else { Vec::new() })
    }
}

#[test]
fn a_session_deferred_while_the_switch_is_off_is_tried_again() {
    let now = Arc::new(Mutex::new(time(0)));
    let clock_now = Arc::clone(&now);
    let clock: crate::retention::Clock = Arc::new(move || *clock_now.lock().unwrap());
    let jobs = DefersOnce::default();
    let (send, receive) = schedule();
    let thread = spawn(jobs.clone(), send.clone(), receive, clock).unwrap();
    send.send(Due::At(key(), time(10 * S))).unwrap();
    *now.lock().unwrap() = time(10 * S);
    send.send(Due::Wake).unwrap();
    let tried = |n: usize| {
        for _ in 0..500 {
            if jobs.0.lock().unwrap().len() >= n {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("tried {} times, not {n}", jobs.0.lock().unwrap().len());
    };
    tried(1);
    // Not again before the retry is due.
    *now.lock().unwrap() = time(11 * S);
    send.send(Due::Wake).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(jobs.0.lock().unwrap().len(), 1);
    *now.lock().unwrap() = time(12 * S);
    send.send(Due::Wake).unwrap();
    tried(2);
    assert_eq!(jobs.0.lock().unwrap()[1], (vec![key()], time(12 * S)));
    thread.stop();
}

fn wait_for(recorded: &Recorded, jobs: usize) {
    for _ in 0..500 {
        if recorded.0.lock().unwrap().len() >= jobs {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "the answering thread asked for {} jobs, not {jobs}",
        recorded.0.lock().unwrap().len()
    );
}

#[test]
fn the_answering_thread_asks_once_each_time_is_due() {
    let now = Arc::new(Mutex::new(time(0)));
    let clock_now = Arc::clone(&now);
    let clock: crate::retention::Clock = Arc::new(move || *clock_now.lock().unwrap());
    let recorded = Recorded::default();
    let (send, receive) = schedule();
    let thread = spawn(recorded.clone(), send.clone(), receive, clock).unwrap();

    // Two requests of one session due at the same time, and one later.
    send.send(Due::At(key(), time(10 * S))).unwrap();
    send.send(Due::At(key(), time(10 * S))).unwrap();
    send.send(Due::At(key(), time(20 * S))).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(recorded.0.lock().unwrap().is_empty(), "nothing due yet");

    *now.lock().unwrap() = time(10 * S);
    send.send(Due::Wake).unwrap();
    wait_for(&recorded, 1);
    assert_eq!(recorded.0.lock().unwrap()[0], (vec![key()], time(10 * S)));

    *now.lock().unwrap() = time(25 * S);
    send.send(Due::Wake).unwrap();
    wait_for(&recorded, 2);
    assert_eq!(recorded.0.lock().unwrap()[1], (vec![key()], time(25 * S)));
    thread.stop();
    assert_eq!(recorded.0.lock().unwrap().len(), 2);
}

#[test]
fn the_answering_thread_sleeps_until_the_next_time_due() {
    // With the system clock, a time due 100 ms from now is answered without a wake-up.
    let recorded = Recorded::default();
    let (send, receive) = schedule();
    let thread = spawn(
        recorded.clone(),
        send.clone(),
        receive,
        Arc::new(Timestamp::now),
    )
    .unwrap();
    let soon = Timestamp::from_micros(Timestamp::now().as_micros() + 100_000);
    send.send(Due::At(key(), soon)).unwrap();
    wait_for(&recorded, 1);
    assert!(recorded.0.lock().unwrap()[0].1 >= soon);
    thread.stop();
}

#[test]
fn reminders_are_off_until_set() {
    let reminders = Reminders::default();
    assert!(!reminders.on());
    let shared = reminders.clone();
    shared.set(true);
    assert!(reminders.on());
    shared.set(false);
    assert!(!reminders.on());
}
