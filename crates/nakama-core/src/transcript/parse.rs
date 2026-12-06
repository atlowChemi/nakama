//! Transcript lines to conversation items (CNV-1, from probe CNV-P1).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use nakama_schema::{Plan, PlanChange, PlanStep, PlanStepStatus};
use serde_json::Value;

use super::item::{
    Answer, AskedQuestion, AssistantText, Compaction, ConversationMeta, DecidedBy, Decision, Image,
    ImageAt, ImageType, InboxPrompt, Item, ItemBody, MAX_INPUT_CHARS, MAX_OUTPUT_CHARS, Notice,
    ParseStats, PeerMessage, PlanEdit, PlanUpdate, Prompt, PromptAuthor, Question, QuestionOutcome,
    QueuedPrompt, Recap, Response, ResponseUsage, ShellCommand, SlashCommand, SubagentLaunch,
    TaskKind, TaskResult, TaskUsage, ToolCall, ToolStatus, Usage,
};
use super::line::{Block, Content, ImageSource, KindOnly, Line, Origin, RawUsage, ResultContent};
use super::sniff::{self, Facts};
use super::text::{self, INTERRUPT_PREFIX, NO_PREFERENCE};

/// Desktop's plan tool.
pub const UPDATE_PLAN: &str = "mcp__ccd_turn__update_plan";
/// Desktop's end-of-turn tool.
pub const WRAP_UP: &str = "mcp__ccd_turn__wrap_up";
/// The question tool.
pub const ASK_USER_QUESTION: &str = "AskUserQuestion";
/// The tools that launch a sub-agent.
const SUBAGENT_TOOLS: [&str; 2] = ["Agent", "Task"];

/// Line kinds the view does not show, read only to be counted (CNV-P1's skip list).
const SKIPPED_KINDS: [&str; 13] = [
    "file-history-snapshot",
    "file-history-delta",
    "api-request",
    "api-request-blob",
    "api-request-shape",
    "atis-latch",
    "tools-used",
    "cost-state",
    "last-prompt",
    "agent-name",
    "relocated",
    "session-owner",
    "mode",
];

/// Line kinds the parser reads.
const READ_KINDS: [&str; 8] = [
    "user",
    "assistant",
    "system",
    "attachment",
    "queue-operation",
    "custom-title",
    "ai-title",
    "permission-mode",
];

/// Lines longer than this are first read for their `type` only.
const PREREAD_BYTES: usize = 64 * 1024;

/// A prompt that arrived through the inbox, as RPL-4 matches it against what Nakama sent.
#[derive(Debug, Clone, Copy)]
pub struct InboxMessage<'a> {
    /// The session whose transcript it is in, as the line names it.
    pub session_id: Option<&'a str>,
    /// The raw text, without Claude Code's wrapper.
    pub text: &'a str,
    /// When the agent received it, in milliseconds since the Unix epoch.
    pub sent_at_ms: Option<i64>,
    /// When it was written to the transcript, in milliseconds since the Unix epoch.
    pub written_at_ms: Option<i64>,
}

/// What Nakama sent, for marking a prompt "Sent from Nakama" (RPL-4 implements it; CNV-1 only
/// asks).
///
/// The parser asks once per inbox prompt, when it reads the line. So RPL-4 must record a send
/// before it posts the message: a prompt read before its record exists stays unmarked. Lines are
/// read only while a conversation is open, so delivery is only observed then; a conversation
/// opened later reads the line again and asks again, against the records kept by then.
pub trait SentMessages: Send + Sync {
    /// Whether Nakama sent `message` to this session.
    fn sent_by_nakama(&self, message: &InboxMessage<'_>) -> bool;
}

/// The items added and changed since the last [`Parser::take_changes`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// New items, in order.
    pub appended: Vec<Item>,
    /// Items already taken that changed since, each whole (a tool call that got its result).
    pub updated: Vec<Item>,
    /// Responses whose usage is new.
    pub usage: Vec<ResponseUsage>,
    /// The conversation's facts, when they changed.
    pub meta: Option<ConversationMeta>,
}

impl Changes {
    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.appended.is_empty()
            && self.updated.is_empty()
            && self.usage.is_empty()
            && self.meta.is_none()
    }
}

/// Which transcript a [`Parser`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranscriptKind {
    /// A session's own transcript. Sub-agent (`isSidechain`) lines are not its own: they are
    /// skipped.
    #[default]
    Session,
    /// A sub-agent's transcript, whose lines are all `isSidechain`.
    Subagent,
}

/// Turns transcript lines into conversation items, one line at a time. Keeps every item, so a
/// result can update the call it answers.
pub struct Parser {
    kind: TranscriptKind,
    sent: Option<Arc<dyn SentMessages>>,
    items: Vec<Item>,
    ids: HashSet<String>,
    calls: HashMap<String, usize>,
    tasks: HashMap<String, usize>,
    usage_seen: HashSet<String>,
    usage: Vec<ResponseUsage>,
    last_command: Option<usize>,
    last_shell: Option<usize>,
    last_compaction: Option<usize>,
    plan: Plan,
    meta: ConversationMeta,
    queue: VecDeque<QueuedPrompt>,
    meta_changed: bool,
    stats: ParseStats,
    taken: usize,
    usage_taken: usize,
    dirty: BTreeSet<usize>,
    /// Where the line being read is in its file, and its length: known when it came through
    /// [`Parser::push_line_at`].
    place: Option<(u64, usize)>,
}

impl fmt::Debug for Parser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parser")
            .field("kind", &self.kind)
            .field("items", &self.items.len())
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new(TranscriptKind::Session)
    }
}

/// What made a prompt.
#[derive(Clone, Copy)]
struct Source<'a> {
    line: &'a Line,
    id: &'a str,
    at_ms: Option<i64>,
    mid_turn: bool,
}

impl Parser {
    /// A parser for a transcript of `kind`.
    #[must_use]
    pub fn new(kind: TranscriptKind) -> Self {
        Self {
            kind,
            sent: None,
            items: Vec::new(),
            ids: HashSet::new(),
            calls: HashMap::new(),
            tasks: HashMap::new(),
            usage_seen: HashSet::new(),
            usage: Vec::new(),
            last_command: None,
            last_shell: None,
            last_compaction: None,
            plan: Plan::default(),
            meta: ConversationMeta::default(),
            queue: VecDeque::new(),
            meta_changed: false,
            stats: ParseStats::default(),
            taken: 0,
            usage_taken: 0,
            dirty: BTreeSet::new(),
            place: None,
        }
    }

    /// Asks `sent` whether each inbox prompt is one Nakama sent.
    #[must_use]
    pub fn with_sent_messages(mut self, sent: Arc<dyn SentMessages>) -> Self {
        self.sent = Some(sent);
        self
    }

    /// Every item so far, in order.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// What was read and left out so far.
    #[must_use]
    pub fn stats(&self) -> &ParseStats {
        &self.stats
    }

    /// The conversation's facts so far.
    #[must_use]
    pub fn meta(&self) -> &ConversationMeta {
        &self.meta
    }

    /// Every response's usage so far, once per response.
    #[must_use]
    pub fn usage(&self) -> &[ResponseUsage] {
        &self.usage
    }

    /// Reads every line of `bytes`, a whole transcript. A last line without its newline is read
    /// too.
    pub fn push_all(&mut self, bytes: &[u8]) {
        for line in bytes.split(|&b| b == b'\n') {
            self.push_line(line);
        }
    }

    /// Reads one line, without its newline. Empty lines are ignored. A line that is not a JSON
    /// object is counted as malformed; when a whole line object ends it (a writer that crashed
    /// mid-line, then wrote the next line after the fragment), that line is still read. Returns
    /// `false` when nothing in the line could be read.
    pub fn push_line(&mut self, line: &[u8]) -> bool {
        self.push_line_from(line, None)
    }

    /// Reads one line, as [`Self::push_line`] does, that starts `at` bytes into its file. Its
    /// images can then be read again from the file ([`ImageAt`]); a line pushed without its place
    /// gives images without one.
    pub fn push_line_at(&mut self, line: &[u8], at: u64) -> bool {
        self.push_line_from(line, Some(at))
    }

    fn push_line_from(&mut self, line: &[u8], at: Option<u64>) -> bool {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.iter().all(u8::is_ascii_whitespace) {
            return true;
        }
        self.stats.lines += 1;
        self.place = at.map(|at| (at, line.len()));
        let read = self.read_line(line);
        let read = read || {
            self.stats.malformed += 1;
            match text::trailing_line(line) {
                Some(start) => {
                    self.stats.lines += 1;
                    self.place = at.map(|at| (at + start as u64, line.len() - start));
                    self.read_line(&line[start..])
                }
                None => false,
            }
        };
        self.place = None;
        read
    }

    /// Reads one line; `false` when it is not a JSON object.
    fn read_line(&mut self, line: &[u8]) -> bool {
        if line.len() > PREREAD_BYTES {
            // A long line of a kind the view does not read is counted from its `type` alone.
            let Ok(kind) = serde_json::from_slice::<KindOnly>(line) else {
                return false;
            };
            let kind = kind.kind.as_deref().unwrap_or_default();
            if !READ_KINDS.contains(&kind) {
                self.count_kind(kind);
                return true;
            }
        }
        let Ok(parsed) = serde_json::from_slice::<Line>(line) else {
            return false;
        };
        self.line(&parsed);
        true
    }

    /// Counts a line longer than the reader takes, which it left unread.
    pub fn push_oversized(&mut self) {
        self.stats.lines += 1;
        self.stats.oversized += 1;
    }

    /// The items added and changed since the last call.
    pub fn take_changes(&mut self) -> Changes {
        let appended = self.items[self.taken..].to_vec();
        let updated = std::mem::take(&mut self.dirty)
            .into_iter()
            .filter(|&index| index < self.taken)
            .map(|index| self.items[index].clone())
            .collect();
        self.taken = self.items.len();
        let usage = self.usage[self.usage_taken..].to_vec();
        self.usage_taken = self.usage.len();
        let meta = std::mem::take(&mut self.meta_changed).then(|| self.meta.clone());
        Changes {
            appended,
            updated,
            usage,
            meta,
        }
    }
}

/// Reading one line.
impl Parser {
    fn line(&mut self, line: &Line) {
        let kind = line.kind.as_deref().unwrap_or_default();
        if line.is_sidechain.0 && self.kind == TranscriptKind::Session {
            self.skip(&[Some(kind), Some("sidechain")]);
            return;
        }
        match kind {
            "user" => self.user(line),
            "assistant" => self.assistant(line),
            "system" => self.system(line),
            "attachment" => self.attachment(line),
            "queue-operation" => self.queue_operation(line),
            "custom-title" => {
                self.set_meta(|meta| &mut meta.title, line.custom_title.owned());
            }
            "ai-title" => {
                self.set_meta(|meta| &mut meta.generated_title, line.ai_title.owned());
            }
            "permission-mode" => {
                self.set_meta(
                    |meta| &mut meta.permission_mode,
                    line.permission_mode.owned(),
                );
            }
            kind => self.count_kind(kind),
        }
    }

    /// Counts a line of a kind that is not read: skipped when the view does not show it, unknown
    /// otherwise.
    fn count_kind(&mut self, kind: &str) {
        if SKIPPED_KINDS.contains(&kind) {
            self.skip(&[Some(kind)]);
        } else {
            self.unknown(&[Some(kind)]);
        }
    }

    fn skip(&mut self, kind: &[Option<&str>]) {
        *self.stats.skipped.entry(text::kind_name(kind)).or_default() += 1;
    }

    fn unknown(&mut self, kind: &[Option<&str>]) {
        *self.stats.unknown.entry(text::kind_name(kind)).or_default() += 1;
    }

    fn set_meta(
        &mut self,
        field: impl FnOnce(&mut ConversationMeta) -> &mut Option<String>,
        value: Option<String>,
    ) {
        let Some(value) = value else { return };
        let slot = field(&mut self.meta);
        if slot.as_deref() != Some(value.as_str()) {
            *slot = Some(value);
            self.meta_changed = true;
        }
    }

    /// Puts the plan in the conversation's facts, with when it changed (`at_ms`), once an
    /// `update_plan` set one: `replaced` says this call set the whole plan, emptied or not. Before
    /// that, a `wrap_up` or a change to no plan says nothing about one.
    fn plan_changed(&mut self, at_ms: Option<i64>, replaced: bool) {
        if self.meta.plan.is_none() && !replaced && self.plan.steps.is_empty() {
            return;
        }
        if self.meta.plan.as_ref() != Some(&self.plan) {
            self.meta.plan = Some(self.plan.clone());
            self.meta.plan_at_ms = at_ms.or(self.meta.plan_at_ms);
            self.meta_changed = true;
        }
    }

    /// A fresh item id: the line's `uuid`, made unique when one line gives several items.
    fn item_id(&mut self, line: &Line, part: usize) -> String {
        let base = line
            .uuid
            .owned()
            .unwrap_or_else(|| format!("line-{}", self.stats.lines));
        let mut id = if part == 0 {
            base.clone()
        } else {
            format!("{base}#{part}")
        };
        let mut n = part;
        while self.ids.contains(&id) {
            n += 1;
            id = format!("{base}#{n}");
        }
        self.ids.insert(id.clone());
        id
    }

    fn push(&mut self, id: String, at_ms: Option<i64>, body: ItemBody) -> usize {
        self.items.push(Item { id, at_ms, body });
        self.items.len() - 1
    }

    fn touch(&mut self, index: usize) {
        if index < self.taken {
            self.dirty.insert(index);
        }
    }

    fn user(&mut self, line: &Line) {
        let at_ms = line.timestamp.as_deref().and_then(text::timestamp_ms);
        let Some(message) = line.message.get() else {
            self.unknown(&[Some("user"), Some("no-message")]);
            return;
        };
        match &message.content {
            Content::Text(content) => {
                let id = self.item_id(line, 0);
                let source = Source {
                    line,
                    id: &id,
                    at_ms,
                    mid_turn: false,
                };
                self.prompt_text(source, content, line.origin.get());
            }
            Content::Blocks(blocks) => self.user_blocks(line, blocks, at_ms),
            Content::None => self.unknown(&[Some("user"), Some("no-content")]),
        }
    }

    fn user_blocks(&mut self, line: &Line, blocks: &[Block], at_ms: Option<i64>) {
        let mut texts = Vec::new();
        let mut images = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            match block.kind.as_deref() {
                Some("tool_result") => self.tool_result(line, block, index, at_ms),
                Some("text") => {
                    let value = block.text.as_deref().unwrap_or_default();
                    if value.starts_with(INTERRUPT_PREFIX) {
                        let id = self.item_id(line, 0);
                        self.push(id, at_ms, ItemBody::Interrupt);
                    } else {
                        texts.push(value);
                    }
                }
                Some("image") => images.push(self.image(block.source.get(), index, None)),
                other => self.unknown(&[Some("user"), other]),
            }
        }
        if texts.is_empty() && images.is_empty() {
            return;
        }
        if line.is_meta.0 {
            self.skip(&[Some("user"), Some("meta")]);
            return;
        }
        let id = self.item_id(line, 0);
        let author = self.author_without_origin();
        self.push(
            id,
            at_ms,
            ItemBody::Prompt(Prompt {
                text: texts.join("\n"),
                images,
                author,
                mid_turn: false,
            }),
        );
    }

    fn author_without_origin(&self) -> PromptAuthor {
        match self.kind {
            TranscriptKind::Session => PromptAuthor::Human,
            TranscriptKind::Subagent => PromptAuthor::ParentAgent,
        }
    }

    /// A prompt line's text, or a queued prompt, by who wrote it.
    fn prompt_text(&mut self, source: Source<'_>, content: &str, origin: Option<&Origin>) {
        let line = source.line;
        if line.is_compact_summary.0 {
            self.compact_summary(source, content);
            return;
        }
        if let Some(mode) = line.permission_mode.owned() {
            self.set_meta(|meta| &mut meta.permission_mode, Some(mode));
        }
        // A prompt repeated after a compaction was already read, whatever it holds.
        if line.repeats_compact_summary.0 {
            self.skip(&[Some("user"), Some("repeats-compact-summary")]);
            return;
        }
        let origin_kind = origin.and_then(|origin| origin.kind.as_deref());
        match origin_kind {
            Some("peer") => return self.peer(source, content, origin),
            Some("task-notification") => return self.task_notification(source, content),
            _ => {}
        }
        if line.is_meta.0 {
            self.skip(&[Some("user"), Some("meta"), origin_kind]);
            return;
        }
        // Lines Claude Code writes itself, whatever origin they carry.
        if self.harness(source, content) {
            return;
        }
        match origin_kind {
            Some("human") => self.prompt(source, content, PromptAuthor::Human),
            Some(other) => {
                let author = PromptAuthor::Other {
                    name: text::kind_name(&[Some(other)]),
                };
                self.prompt(source, content, author);
            }
            None => {
                if content.trim_start().starts_with("<task-notification>") {
                    self.task_notification(source, content);
                } else if self.kind == TranscriptKind::Session
                    && let Some(tag) = text::sole_tag(content)
                {
                    // One tag and nothing else, and no origin saying a person typed it: a harness
                    // line of a kind not known yet. (Typed markup with a human origin stays a
                    // prompt, and so does a sub-agent's prompt, which never has an origin.)
                    self.unknown(&[Some("user"), Some("tag"), Some(tag)]);
                } else {
                    let author = self.author_without_origin();
                    self.prompt(source, content, author);
                }
            }
        }
    }

    /// A line Claude Code wrote for the user to see: a slash command or its output, a shell
    /// command or its output, or the caveat before them. Returns whether `content` was one.
    fn harness(&mut self, source: Source<'_>, content: &str) -> bool {
        if let Some((name, args)) = text::command(content) {
            self.slash_command(source, Some(name), args, None);
        } else if let Some(output) = text::command_output(content) {
            self.command_output(source, output);
        } else if let Some(command) = text::shell_input(content) {
            let index = self.push(
                source.id.to_owned(),
                source.at_ms,
                ItemBody::ShellCommand(ShellCommand {
                    command: Some(command),
                    output: None,
                    error: None,
                }),
            );
            self.last_shell = Some(index);
        } else if let Some((output, error)) = text::shell_output(content) {
            let output = output.map(|text| text::cut(text, MAX_OUTPUT_CHARS).0);
            let error = error.map(|text| text::cut(text, MAX_OUTPUT_CHARS).0);
            if let Some(index) = self.last_shell.take()
                && let ItemBody::ShellCommand(shell) = &mut self.items[index].body
            {
                shell.output = output;
                shell.error = error;
                self.touch(index);
            } else {
                self.push(
                    source.id.to_owned(),
                    source.at_ms,
                    ItemBody::ShellCommand(ShellCommand {
                        command: None,
                        output,
                        error,
                    }),
                );
            }
        } else if content.trim_start().starts_with("<local-command-caveat>") {
            self.skip(&[Some("user"), Some("caveat")]);
        } else {
            return false;
        }
        true
    }

    fn prompt(&mut self, source: Source<'_>, content: &str, author: PromptAuthor) {
        self.push(
            source.id.to_owned(),
            source.at_ms,
            ItemBody::Prompt(Prompt {
                text: content.to_owned(),
                images: Vec::new(),
                author,
                mid_turn: source.mid_turn,
            }),
        );
    }

    fn peer(&mut self, source: Source<'_>, content: &str, origin: Option<&Origin>) {
        let unwrapped = text::unwrap_peer(content);
        let line = source.line;
        let from = origin.and_then(|origin| origin.from.owned());
        let envelope = unwrapped.envelope.as_ref();
        let addressed = envelope.is_some()
            || from.as_deref().is_some_and(|from| from.starts_with("uds:"))
            || origin.is_some_and(|origin| origin.name.0.is_some());
        if addressed {
            let body = origin
                .and_then(|origin| origin.body.owned())
                .unwrap_or_else(|| unwrapped.text.clone());
            let sender = origin
                .and_then(|origin| origin.name.owned())
                .or_else(|| envelope.and_then(|envelope| envelope.from_name.clone()));
            let reply_address = from
                .filter(|from| from != "unknown")
                .or_else(|| envelope.and_then(|envelope| envelope.from.clone()));
            let sender_mode = origin
                .and_then(|origin| origin.from_mode.owned())
                .or_else(|| envelope.and_then(|envelope| envelope.from_mode.clone()));
            self.push(
                source.id.to_owned(),
                source.at_ms,
                ItemBody::PeerMessage(PeerMessage {
                    text: body,
                    sender,
                    reply_address,
                    sender_mode,
                    sent_at_ms: line.sent_at_ms.0,
                    mid_turn: source.mid_turn,
                }),
            );
            return;
        }
        let sent_from_nakama = self.sent.as_ref().is_some_and(|sent| {
            sent.sent_by_nakama(&InboxMessage {
                session_id: line.session_id.as_deref(),
                text: &unwrapped.text,
                sent_at_ms: line.sent_at_ms.0,
                written_at_ms: source.at_ms,
            })
        });
        let author = PromptAuthor::Inbox(InboxPrompt {
            sent_at_ms: line.sent_at_ms.0,
            sent_from_nakama,
        });
        self.prompt(source, &unwrapped.text, author);
    }

    fn task_notification(&mut self, source: Source<'_>, content: &str) {
        let Some(notification) = text::notification(content) else {
            self.prompt(
                source,
                content,
                PromptAuthor::Other {
                    name: "task-notification".to_owned(),
                },
            );
            return;
        };
        let call = notification
            .tool_use_id
            .as_ref()
            .and_then(|id| self.calls.get(id))
            .or_else(|| {
                notification
                    .task_id
                    .as_ref()
                    .and_then(|id| self.tasks.get(id))
            })
            .copied();
        let (task, label) = match call.map(|index| &self.items[index].body) {
            Some(ItemBody::ToolCall(call)) => {
                let task = if SUBAGENT_TOOLS.contains(&call.name.as_str()) {
                    TaskKind::Subagent
                } else {
                    TaskKind::Command
                };
                let label = call
                    .input
                    .get("description")
                    .and_then(Value::as_str)
                    .filter(|label| !label.trim().is_empty())
                    .map(str::to_owned);
                (task, label)
            }
            _ => (TaskKind::Unknown, None),
        };
        let usage = (notification.tokens.is_some()
            || notification.tool_uses.is_some()
            || notification.duration_ms.is_some())
        .then_some(TaskUsage {
            tokens: notification.tokens,
            tool_uses: notification.tool_uses,
            duration_ms: notification.duration_ms,
        });
        self.push(
            source.id.to_owned(),
            source.at_ms,
            ItemBody::TaskResult(TaskResult {
                task_id: notification.task_id.unwrap_or_default(),
                tool_use_id: notification.tool_use_id,
                task,
                label,
                status: notification.status,
                summary: notification.summary.filter(|summary| !summary.is_empty()),
                result: notification.result.filter(|result| !result.is_empty()),
                usage,
            }),
        );
    }

    fn compact_summary(&mut self, source: Source<'_>, content: &str) {
        if let Some(index) = self.last_compaction.take()
            && let ItemBody::Compaction(compaction) = &mut self.items[index].body
            && compaction.summary.is_none()
        {
            compaction.summary = Some(content.to_owned());
            self.touch(index);
            return;
        }
        self.push(
            source.id.to_owned(),
            source.at_ms,
            ItemBody::Compaction(Compaction {
                trigger: None,
                pre_tokens: None,
                post_tokens: None,
                summary: Some(content.to_owned()),
            }),
        );
    }

    fn slash_command(
        &mut self,
        source: Source<'_>,
        name: Option<String>,
        args: Option<String>,
        output: Option<String>,
    ) {
        let index = self.push(
            source.id.to_owned(),
            source.at_ms,
            ItemBody::SlashCommand(SlashCommand { name, args, output }),
        );
        self.last_command = Some(index);
    }

    fn command_output(&mut self, source: Source<'_>, output: String) {
        if let Some(index) = self.last_command.take()
            && let ItemBody::SlashCommand(command) = &mut self.items[index].body
            && command.output.is_none()
        {
            command.output = Some(output);
            self.touch(index);
            return;
        }
        self.slash_command(source, None, None, Some(output));
        self.last_command = None;
    }

    /// An image block of the line being read: block `block` of its message, or block `part` of
    /// that block's tool result. Where it is goes with it only when the view may show it
    /// ([`sniff::decide`]).
    fn image(&self, source: Option<&ImageSource>, block: usize, part: Option<usize>) -> Image {
        let facts = Facts {
            declared: source
                .and_then(|source| source.media_type.as_deref())
                .and_then(ImageType::parse),
            base64: source.is_some_and(|source| source.kind.is("base64")),
            bytes: source.and_then(|source| source.data.bytes),
            probe: source.and_then(|source| source.data.probe),
        };
        let decided = sniff::decide(&facts);
        let size = facts
            .probe
            .filter(|probe| Some(probe.kind) == facts.declared);
        let at = |bytes: u64| -> Option<ImageAt> {
            let (line_at, line_bytes) = self.place?;
            Some(ImageAt {
                line_at,
                line_bytes: u32::try_from(line_bytes).ok()?,
                block: u32::try_from(block).ok()?,
                part: match part {
                    Some(part) => Some(u32::try_from(part).ok()?),
                    None => None,
                },
                bytes,
            })
        };
        Image {
            media_type: facts.declared,
            bytes: facts.bytes.unwrap_or(0),
            width: size.map(|size| size.width),
            height: size.map(|size| size.height),
            refused: decided.err(),
            at: decided.ok().and_then(|shown| at(shown.bytes)),
        }
    }

    /// The images in a tool result, block `block` of its message.
    fn result_images(&self, block: &Block, index: usize) -> Vec<Image> {
        let ResultContent::Blocks(parts) = &block.content else {
            return Vec::new();
        };
        parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.kind.is("image"))
            .map(|(part, image)| self.image(image.source.get(), index, Some(part)))
            .collect()
    }

    fn tool_result(&mut self, line: &Line, block: &Block, block_index: usize, at_ms: Option<i64>) {
        let Some(index) = block
            .tool_use_id
            .as_deref()
            .and_then(|id| self.calls.get(id))
            .copied()
        else {
            self.skip(&[Some("user"), Some("tool_result"), Some("no-call")]);
            return;
        };
        let started = self.items[index].at_ms;
        let duration_ms = at_ms
            .zip(started)
            .and_then(|(end, start)| u64::try_from(end - start).ok());
        let denied = line.tool_denial_kind.0.is_some()
            || line
                .permission_decision
                .get()
                .is_some_and(|decision| decision.decision.is("reject"));
        let failed = block.is_error.0;
        let result = line.tool_use_result.get();
        let images = self.result_images(block, block_index);
        let mut task = None;
        match &mut self.items[index].body {
            ItemBody::ToolCall(call) => {
                call.status = if denied {
                    ToolStatus::Denied
                } else if failed {
                    ToolStatus::Failed
                } else {
                    ToolStatus::Succeeded
                };
                if let Some(output) = text::result_text(&block.content) {
                    let (output, truncated) = text::cut(output, MAX_OUTPUT_CHARS);
                    call.output = Some(output);
                    call.output_truncated = truncated;
                }
                call.images = images;
                call.decision = decision(line);
                call.duration_ms = duration_ms;
                if let Some(result) = result {
                    if let Some(agent_id) = result.agent_id.owned() {
                        task = Some(agent_id.clone());
                        call.subagent = Some(SubagentLaunch {
                            agent_id,
                            background: result.is_async.0,
                        });
                    }
                    if let Some(id) = result.background_task_id.owned() {
                        task = Some(id.clone());
                        call.background_task_id = Some(id);
                    }
                }
            }
            ItemBody::Question(question) => {
                question.outcome = if denied || failed {
                    QuestionOutcome::Declined
                } else {
                    answered(&question.questions, result.and_then(|r| r.answers.get()))
                };
            }
            _ => {}
        }
        if let Some(task) = task {
            self.tasks.insert(task, index);
        }
        self.touch(index);
    }

    fn assistant(&mut self, line: &Line) {
        let at_ms = line.timestamp.as_deref().and_then(text::timestamp_ms);
        let Some(message) = line.message.get() else {
            self.unknown(&[Some("assistant"), Some("no-message")]);
            return;
        };
        let response = Response {
            message_id: message.id.owned(),
            model: message.model.owned(),
        };
        if let (Some(id), Some(usage)) = (message.id.as_deref(), message.usage.get())
            && self.usage_seen.insert(id.to_owned())
        {
            self.usage.push(ResponseUsage {
                message_id: id.to_owned(),
                model: message.model.owned(),
                at_ms,
                usage: usage_of(usage),
            });
        }
        let Content::Blocks(blocks) = &message.content else {
            if let Content::Text(content) = &message.content {
                self.assistant_text(line, 0, at_ms, content, &response, false);
            }
            return;
        };
        for (part, block) in blocks.iter().enumerate() {
            match block.kind.as_deref() {
                Some("text") => {
                    let content = block.text.as_deref().unwrap_or_default();
                    self.assistant_text(line, part, at_ms, content, &response, false);
                }
                Some("thinking") => {
                    let content = block.thinking.as_deref().unwrap_or_default();
                    self.assistant_text(line, part, at_ms, content, &response, true);
                }
                Some("tool_use") => self.tool_use(line, part, at_ms, block, &response),
                other => self.unknown(&[Some("assistant"), other]),
            }
        }
    }

    fn assistant_text(
        &mut self,
        line: &Line,
        part: usize,
        at_ms: Option<i64>,
        content: &str,
        response: &Response,
        thinking: bool,
    ) {
        if content.trim().is_empty() {
            self.skip(&[Some("assistant"), Some("empty")]);
            return;
        }
        let id = self.item_id(line, part);
        let text = AssistantText {
            text: content.to_owned(),
            response: response.clone(),
        };
        let body = if thinking {
            ItemBody::Thinking(text)
        } else {
            ItemBody::Text(text)
        };
        self.push(id, at_ms, body);
    }

    fn tool_use(
        &mut self,
        line: &Line,
        part: usize,
        at_ms: Option<i64>,
        block: &Block,
        response: &Response,
    ) {
        let Some(tool_use_id) = block.id.owned() else {
            self.unknown(&[Some("assistant"), Some("tool_use"), Some("no-id")]);
            return;
        };
        let name = block.name.owned().unwrap_or_default();
        let mut input = block.input.clone().unwrap_or(Value::Null);
        let body = match name.as_str() {
            ASK_USER_QUESTION => ItemBody::Question(Question {
                tool_use_id: tool_use_id.clone(),
                questions: questions(&input),
                outcome: QuestionOutcome::Pending,
                response: response.clone(),
            }),
            UPDATE_PLAN => {
                let edit = plan_edit(&input);
                self.plan = match &edit {
                    (PlanEdit::Replace, Some(plan)) => plan.clone(),
                    (PlanEdit::Progress(change), _) => change.apply(self.plan.clone()),
                    (PlanEdit::Replace, None) => self.plan.clone(),
                };
                self.plan_changed(at_ms, matches!(edit, (PlanEdit::Replace, Some(_))));
                ItemBody::PlanUpdate(PlanUpdate {
                    tool_use_id: tool_use_id.clone(),
                    edit: edit.0,
                    plan: self.plan.clone(),
                    response: response.clone(),
                })
            }
            WRAP_UP => {
                // Claude Desktop checks off the step in progress when the turn is wrapped up.
                for step in &mut self.plan.steps {
                    if step.status == PlanStepStatus::InProgress {
                        step.status = PlanStepStatus::Completed;
                    }
                }
                self.plan_changed(at_ms, false);
                ItemBody::Recap(Recap {
                    tool_use_id: tool_use_id.clone(),
                    recap: string_field(&input, "recap").unwrap_or_default(),
                    ask: string_field(&input, "ask"),
                    response: response.clone(),
                })
            }
            _ => ItemBody::ToolCall(ToolCall {
                tool_use_id: tool_use_id.clone(),
                name,
                input_truncated: text::cut_strings(&mut input, MAX_INPUT_CHARS),
                input,
                response: response.clone(),
                status: ToolStatus::Running,
                output: None,
                output_truncated: false,
                decision: None,
                duration_ms: None,
                subagent: None,
                background_task_id: None,
                images: Vec::new(),
            }),
        };
        let id = self.item_id(line, part);
        let index = self.push(id, at_ms, body);
        self.calls.insert(tool_use_id, index);
    }

    fn system(&mut self, line: &Line) {
        let at_ms = line.timestamp.as_deref().and_then(text::timestamp_ms);
        match line.subtype.as_deref() {
            Some("compact_boundary") => {
                let metadata = line.compact_metadata.get();
                let id = self.item_id(line, 0);
                let index = self.push(
                    id,
                    at_ms,
                    ItemBody::Compaction(Compaction {
                        trigger: metadata.and_then(|m| m.trigger.owned()),
                        pre_tokens: metadata.and_then(|m| m.pre_tokens.unsigned()),
                        post_tokens: metadata.and_then(|m| m.post_tokens.unsigned()),
                        summary: None,
                    }),
                );
                self.last_compaction = Some(index);
            }
            Some("informational") => {
                let Some(content) = line.content.owned() else {
                    self.unknown(&[Some("system"), Some("informational")]);
                    return;
                };
                let id = self.item_id(line, 0);
                self.push(
                    id,
                    at_ms,
                    ItemBody::Notice(Notice {
                        level: line.level.owned(),
                        text: text::strip_ansi(&content),
                    }),
                );
            }
            Some("local_command") => {
                let content = line.content.as_deref().unwrap_or_default();
                let id = self.item_id(line, 0);
                let source = Source {
                    line,
                    id: &id,
                    at_ms,
                    mid_turn: false,
                };
                if !self.harness(source, content) {
                    self.skip(&[Some("system"), Some("local_command")]);
                }
            }
            Some(subtype @ ("stop_hook_summary" | "turn_duration")) => {
                self.skip(&[Some("system"), Some(subtype)]);
            }
            other => self.unknown(&[Some("system"), other]),
        }
    }

    fn attachment(&mut self, line: &Line) {
        let Some(attachment) = line.attachment.get() else {
            self.unknown(&[Some("attachment")]);
            return;
        };
        if !attachment.kind.is("queued_command") {
            self.skip(&[Some("attachment"), attachment.kind.as_deref()]);
            return;
        }
        let Some(prompt) = attachment.prompt.as_deref() else {
            self.skip(&[Some("attachment"), Some("queued_command"), Some("empty")]);
            return;
        };
        let at_ms = line.timestamp.as_deref().and_then(text::timestamp_ms);
        let id = self.item_id(line, 0);
        let source = Source {
            line,
            id: &id,
            at_ms,
            mid_turn: true,
        };
        let origin = attachment.origin.get();
        match origin.and_then(|origin| origin.kind.as_deref()) {
            Some("peer") => self.peer(source, prompt, origin),
            Some("task-notification") => self.task_notification(source, prompt),
            Some("human") | None if !attachment.is_meta.0 => {
                self.prompt(source, prompt, PromptAuthor::Human);
            }
            other => self.skip(&[Some("attachment"), Some("queued_command"), other]),
        }
    }

    fn queue_operation(&mut self, line: &Line) {
        let at_ms = line.timestamp.as_deref().and_then(text::timestamp_ms);
        match line.operation.as_deref() {
            Some("enqueue") => {
                if let Some(text) = line.content.owned() {
                    self.queue.push_back(QueuedPrompt { text, at_ms });
                }
            }
            Some("dequeue") => {
                self.queue.pop_front();
            }
            Some("remove") => {
                // A remove names its prompt; one that matches nothing waiting changes nothing.
                if let Some(position) = line
                    .content
                    .as_deref()
                    .and_then(|content| self.queue.iter().position(|q| q.text == content))
                {
                    self.queue.remove(position);
                }
            }
            other => {
                self.unknown(&[Some("queue-operation"), other]);
                return;
            }
        }
        let queued: Vec<QueuedPrompt> = self.queue.iter().cloned().collect();
        if queued != self.meta.queued {
            self.meta.queued = queued;
            self.meta_changed = true;
        }
    }
}

fn decision(line: &Line) -> Option<Decision> {
    if let Some(decision) = line.permission_decision.get() {
        let by = match decision.source.as_deref() {
            Some("config") => DecidedBy::Config,
            Some("hook") => DecidedBy::Hook,
            Some(source) if source.starts_with("user") => DecidedBy::User,
            _ => DecidedBy::Other,
        };
        return Some(Decision {
            allowed: !decision.decision.is("reject"),
            by,
        });
    }
    match line.tool_denial_kind.as_deref() {
        Some("user-rejected") => Some(Decision {
            allowed: false,
            by: DecidedBy::User,
        }),
        Some(_) => Some(Decision {
            allowed: false,
            by: DecidedBy::Other,
        }),
        None => None,
    }
}

fn string_field(input: &Value, name: &str) -> Option<String> {
    input
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn questions(input: &Value) -> Vec<AskedQuestion> {
    input
        .get("questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|question| {
            Some(AskedQuestion {
                question: question.get("question")?.as_str()?.to_owned(),
                header: string_field(question, "header"),
                multi_select: question
                    .get("multiSelect")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                options: question
                    .get("options")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|option| option.get("label")?.as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect()
}

fn answered(
    asked: &[AskedQuestion],
    answers: Option<&std::collections::BTreeMap<String, Value>>,
) -> QuestionOutcome {
    let Some(answers) = answers else {
        return QuestionOutcome::Answered {
            answers: Vec::new(),
        };
    };
    let mut ordered: Vec<Answer> = Vec::new();
    let mut seen = HashSet::new();
    let asked_order = asked.iter().map(|q| q.question.as_str());
    let rest = answers.keys().map(String::as_str);
    for question in asked_order.chain(rest) {
        if !seen.insert(question) {
            continue;
        }
        let Some(value) = answers.get(question) else {
            continue;
        };
        let answer = match value {
            Value::String(answer) if answer == NO_PREFERENCE => None,
            Value::String(answer) => Some(answer.clone()),
            Value::Array(labels) => Some(
                labels
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            _ => continue,
        };
        ordered.push(Answer {
            question: question.to_owned(),
            answer,
        });
    }
    if !ordered.is_empty() && ordered.iter().all(|answer| answer.answer.is_none()) {
        QuestionOutcome::Skipped
    } else {
        QuestionOutcome::Answered { answers: ordered }
    }
}

/// An `update_plan` input as an edit, with the plan for a replacement.
fn plan_edit(input: &Value) -> (PlanEdit, Option<Plan>) {
    if let Some(items) = input.get("items").and_then(Value::as_array) {
        let steps = items
            .iter()
            .filter_map(|item| {
                let content = item.get("content")?.as_str()?.to_owned();
                let status = match item.get("status").and_then(Value::as_str) {
                    Some("in_progress") => PlanStepStatus::InProgress,
                    Some("completed") => PlanStepStatus::Completed,
                    _ => PlanStepStatus::Pending,
                };
                Some(PlanStep { content, status })
            })
            .collect();
        return (PlanEdit::Replace, Some(Plan { steps }));
    }
    let positions = |value: Option<&Value>| -> Vec<u32> {
        match value {
            Some(Value::Array(values)) => values
                .iter()
                .filter_map(|value| value.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect(),
            Some(value) => value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .into_iter()
                .collect(),
            None => Vec::new(),
        }
    };
    let change = PlanChange {
        advance: input
            .get("advance")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        done: positions(input.get("done")),
        start: positions(input.get("start")).first().copied(),
    };
    (PlanEdit::Progress(change), None)
}

fn usage_of(raw: &RawUsage) -> Usage {
    let cache = raw.cache_creation.get();
    let server = raw.server_tool_use.get();
    Usage {
        input_tokens: raw.input_tokens.count(),
        output_tokens: raw.output_tokens.count(),
        cache_creation_input_tokens: raw.cache_creation_input_tokens.count(),
        cache_read_input_tokens: raw.cache_read_input_tokens.count(),
        cache_creation_5m_tokens: cache.map_or(0, |c| c.ephemeral_5m_input_tokens.count()),
        cache_creation_1h_tokens: cache.map_or(0, |c| c.ephemeral_1h_input_tokens.count()),
        thinking_tokens: raw
            .output_tokens_details
            .get()
            .map_or(0, |d| d.thinking_tokens.count()),
        web_search_requests: server.map_or(0, |s| s.web_search_requests.count()),
        web_fetch_requests: server.map_or(0, |s| s.web_fetch_requests.count()),
        service_tier: raw.service_tier.owned(),
        speed: raw.speed.owned(),
    }
}
