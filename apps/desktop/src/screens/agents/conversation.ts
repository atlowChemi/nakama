/**
 * The open conversation as the view draws it (PRD 08 FR-5, FR-8, FR-8a): the items the backend's
 * transcript reader sends, kept in order and updated in place, and what each says in words. Every
 * text here is agent or user output: render it as text, or through `Markdown`, never as HTML.
 */
import type {
  ShownQuestion,
  QuestionState,
  ToolCallState,
} from '@nakama/ui/conversation/conversation';
import { pickedOptions } from '@nakama/ui/conversation/conversation';
import { commandLanguage } from '@nakama/ui/markdown/highlight';
import { prettyJson } from '@nakama/ui/markdown/json';

import type {
  ConversationChange,
  ConversationMeta,
  Decision,
  Item,
  JsonValue,
  OpenConversationError,
  Prompt,
  Question,
  TaskResult,
  ToolCall,
  Unavailable,
} from '../../bindings';

/** One open conversation's items and facts. Changed in place by {@link applyChange}. */
export interface ConversationState {
  /** Every item, in the order it was written. */
  readonly items: Item[];
  /**
   * The items' ids, in order, for the feed. A new array only when an item is added or a reset
   * forgets them, so an item rewritten in place does not change it.
   */
  keys: readonly string[];
  /** Each item's index in {@link items}, by id. */
  readonly index: Map<string, number>;
  /** The conversation's facts: its title, permission mode, queued prompts. */
  meta: ConversationMeta | null;
  /** Every line written so far has been read once. */
  loaded: boolean;
  /** Why the transcript cannot be read right now; null while it can. */
  unavailable: Unavailable | null;
}

/** A conversation before anything was read. */
export function emptyConversation(): ConversationState {
  return { items: [], keys: [], index: new Map(), meta: null, loaded: false, unavailable: null };
}

/**
 * Puts `item` in place: replaces the item with its id, or adds it at the end. Returns the id when
 * the item is new.
 */
function put(state: ConversationState, item: Item): string | null {
  const at = state.index.get(item.id);
  if (at !== undefined) {
    state.items[at] = item;
    return null;
  }
  state.index.set(item.id, state.items.length);
  state.items.push(item);
  return item.id;
}

/**
 * Applies one change the backend sent for the open conversation, in place: a reset forgets
 * everything, items are added or replaced by id, and the transcript being unreadable keeps what
 * was read (FR-8). Usage is not the view's (USG-5).
 */
export function applyChange(state: ConversationState, change: ConversationChange): void {
  switch (change.event) {
    case 'reset':
      state.items.length = 0;
      state.keys = [];
      state.index.clear();
      state.meta = null;
      state.loaded = false;
      state.unavailable = null;
      break;
    case 'items': {
      state.unavailable = null;
      const added: string[] = [];
      for (const item of [...change.appended, ...change.updated]) {
        const id = put(state, item);
        if (id !== null) added.push(id);
      }
      if (added.length > 0) state.keys = [...state.keys, ...added];
      break;
    }
    case 'meta':
      state.meta = change.meta;
      break;
    case 'loaded':
      state.unavailable = null;
      state.loaded = true;
      break;
    case 'unavailable':
      state.unavailable = change.reason;
      break;
  }
}

/** What the conversation area says when there is no conversation to show. */
export const CONVERSATION_TEXT = {
  loading: 'Reading the conversation…',
  empty: {
    title: 'Nothing said yet',
    hint: 'Prompts, Claude’s messages and the tools it runs show here as they are written.',
  },
  missing: {
    title: 'The transcript is gone',
    hint: 'The file this session’s agent wrote its conversation to is no longer there. The details stay beside it.',
  },
  unreadable: {
    title: 'The transcript cannot be read',
    hint: 'Nakama has no permission to read the file, or it is damaged. The details stay beside it.',
  },
  noTranscript: {
    title: 'No transcript yet',
    hint: 'The agent has not said where it writes this conversation. It shows here once it does.',
  },
  /** The agent named a file, but not as a path Nakama reads. */
  notATranscript: {
    title: 'The transcript cannot be read',
    hint: 'The agent named a transcript Nakama does not read: an absolute path to a .jsonl file. The details stay beside it.',
  },
  /** Nakama no longer has the session: it ended and was removed, or it is ignored now. */
  noSession: {
    title: 'The session is gone',
    hint: 'Nakama no longer has this session, so there is no conversation to read.',
  },
  /** Above what was read, when the file went away after. */
  stale: 'The transcript cannot be read right now. What was read before still shows.',
} as const;

/** The block the conversation area shows when the transcript cannot be read (FR-8). */
export function unavailableText(reason: Unavailable): { title: string; hint: string } {
  return reason === 'missing' ? CONVERSATION_TEXT.missing : CONVERSATION_TEXT.unreadable;
}

/**
 * Why a conversation could not be opened, as a block. `reported` is whether the session's agent
 * named a transcript: the backend refuses one that is not an absolute `.jsonl` path, and says so
 * the same way as none.
 */
export function openErrorText(
  error: OpenConversationError,
  reported: boolean,
): { title: string; hint: string } {
  switch (error.kind) {
    case 'unavailable':
      return {
        title: 'The conversation cannot be read',
        hint: 'Nakama could not open its session database.',
      };
    case 'storage':
      return { title: 'The conversation cannot be read', hint: error.message };
    case 'no_session':
      return CONVERSATION_TEXT.noSession;
    case 'not_main_window':
      return {
        title: 'The conversation cannot be read',
        hint: 'Only Nakama’s main window reads conversations.',
      };
    case 'no_transcript':
      break;
  }
  return reported ? CONVERSATION_TEXT.notATranscript : CONVERSATION_TEXT.noTranscript;
}

const OPEN_ERROR_KINDS = new Set<string>([
  'unavailable',
  'storage',
  'no_session',
  'no_transcript',
  'not_main_window',
]);

/** Whether `cause` is `open_conversation`'s error. */
export function isOpenConversationError(cause: unknown): cause is OpenConversationError {
  return (
    typeof cause === 'object' &&
    cause !== null &&
    'kind' in cause &&
    typeof cause.kind === 'string' &&
    OPEN_ERROR_KINDS.has(cause.kind)
  );
}

/** A message's heading: who wrote it, whether it is the user's own, and a small mark. */
export interface Byline {
  readonly author: string;
  readonly tone: 'own' | 'other';
  readonly mark: string | null;
}

/** Who a prompt is from (FR-5; decided in CNV-P1: Nakama's own messages read as the user's). */
export function promptByline(prompt: Prompt): Byline {
  const { author } = prompt;
  switch (author.type) {
    case 'human':
      return { author: 'You', tone: 'own', mark: null };
    case 'inbox':
      return author.sent_from_nakama
        ? { author: 'You', tone: 'own', mark: 'Sent from Nakama' }
        : { author: 'Message from another session', tone: 'other', mark: null };
    case 'parent_agent':
      return { author: 'From the main agent', tone: 'other', mark: null };
    case 'other':
      break;
  }
  return { author: author.name, tone: 'other', mark: null };
}

/** A message from another session, labelled with its sender when it gave one. */
export function peerByline(sender: string | null | undefined): Byline {
  return { author: 'Message from another session', tone: 'other', mark: sender ?? null };
}

/** A string field of a tool's input, when it has one. */
function field(input: JsonValue, name: string): string | null {
  if (typeof input !== 'object' || input === null || Array.isArray(input)) return null;
  const value = input[name];
  return typeof value === 'string' && value !== '' ? value : null;
}

/** The input field each tool acts on, for its one line. */
const DETAIL_FIELD: Readonly<Record<string, string>> = {
  Bash: 'command',
  Read: 'file_path',
  Write: 'file_path',
  Edit: 'file_path',
  MultiEdit: 'file_path',
  NotebookEdit: 'notebook_path',
  Glob: 'pattern',
  Grep: 'pattern',
  WebFetch: 'url',
  WebSearch: 'query',
  Task: 'description',
  Agent: 'description',
  Skill: 'skill',
};

/** Fields tried in order for a tool not in {@link DETAIL_FIELD}. */
const FALLBACK_FIELDS = ['command', 'file_path', 'path', 'url', 'query', 'pattern', 'description'];

/** The input field a tool call's one line shows, when it has one. */
function detailField(call: ToolCall): string | null {
  const known = DETAIL_FIELD[call.name];
  if (known) return field(call.input, known) === null ? null : known;
  return FALLBACK_FIELDS.find((name) => field(call.input, name) !== null) ?? null;
}

/** What a tool call acts on, in one line: the command, the path or the pattern (FR-5). */
export function toolDetail(call: ToolCall): string | null {
  const name = detailField(call);
  const found = name === null ? null : field(call.input, name);
  return found === null ? null : found.replaceAll(/\s+/gu, ' ').trim();
}

/**
 * A tool call's input as pretty-printed JSON, for its expanded row; null when it would say nothing
 * more than its one line: a command (Bash), whose line is the code, an input that is empty or not
 * an object or array, or one whose only field is the one the line shows (a Read's path).
 */
export function toolInput(call: ToolCall): string | null {
  if (commandLanguage(call.name)) return null;
  const { input } = call;
  if (typeof input !== 'object' || input === null) return null;
  if (Array.isArray(input)) return input.length === 0 ? null : prettyJson(input);
  const fields = Object.keys(input);
  if (fields.length === 0) return null;
  if (fields.length === 1 && fields[0] === detailField(call)) return null;
  return prettyJson(input);
}

/** Where a tool call stands, for its row. */
export function toolState(call: ToolCall): ToolCallState {
  return call.status;
}

/**
 * Who let a tool call run or stopped it, when worth saying (decided in CNV-P1): always when Nakama
 * decided, and when the user or a setting denied it. Allowed by the user or a setting goes unsaid.
 */
export function decisionText(decision: Decision | null | undefined): string | null {
  if (!decision) return null;
  if (decision.by === 'hook')
    return decision.allowed ? 'Allowed from Nakama' : 'Denied from Nakama';
  if (decision.allowed) return null;
  if (decision.by === 'user') return 'Denied by you';
  if (decision.by === 'config') return 'Denied by your permission settings';
  return 'Denied';
}

/** A background task's result: its launching call's description, or "Background task". */
export function taskLabel(task: TaskResult): string {
  return task.label ?? 'Background task';
}

/** A background task's state in words, when it gave one. */
export function taskStatus(task: TaskResult): string | null {
  if (!task.status) return null;
  const status = task.status.replaceAll('_', ' ');
  return status.charAt(0).toUpperCase() + status.slice(1);
}

/** An agent's questions, as the question card shows them. */
export function questionView(question: Question): {
  state: QuestionState;
  questions: ShownQuestion[];
} {
  const { outcome } = question;
  const answers = outcome.state === 'answered' ? outcome.answers : [];
  const questions = question.questions.map((asked): ShownQuestion => {
    const answer = answers.find((candidate) => candidate.question === asked.question);
    const base = {
      question: asked.question,
      header: asked.header ?? null,
      multiSelect: asked.multi_select,
      options: asked.options,
    };
    // Answered "[No preference]" on Desktop: the agent records no answer.
    if (answer && answer.answer === null) return { ...base, picked: [], skipped: true };
    const { picked, other } = pickedOptions(
      asked.options,
      answer?.answer ?? null,
      asked.multi_select,
    );
    return { ...base, picked, other };
  });
  return { state: outcome.state, questions };
}

const CLOCK = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });

/** When an item was written, as a clock time and an ISO date; nulls when unknown. */
export function itemTime(atMs: number | null | undefined): {
  time: string | null;
  datetime: string | null;
} {
  if (atMs === null || atMs === undefined) return { time: null, datetime: null };
  const date = new Date(atMs);
  return { time: CLOCK.format(date), datetime: date.toISOString() };
}

/** A slash command's one line: `/name args`. */
export function slashText(
  name: string | null | undefined,
  args: string | null | undefined,
): string {
  const command = name ? (name.startsWith('/') ? name : `/${name}`) : 'Command';
  return args ? `${command} ${args}` : command;
}

/** "Conversation compacted", with how far when known: "from 120k to 18k tokens". */
export function compactionText(
  pre: number | null | undefined,
  post: number | null | undefined,
): string {
  if (pre === null || pre === undefined || post === null || post === undefined) {
    return 'Conversation compacted';
  }
  return `Conversation compacted from ${tokens(pre)} to ${tokens(post)} tokens`;
}

function tokens(count: number): string {
  return count >= 1000 ? `${Math.round(count / 1000)}k` : String(count);
}
