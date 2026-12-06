import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';

import {
  type ConfirmOutcome,
  type ConnectionStatus,
  type ConversationChange,
  type ImageAt,
  type ImageData,
  type DecidedPermission,
  events,
  type InstallerError,
  type Item,
  type MessagingError,
  type OpenConversationError,
  type PendingPermission,
  type RevealError,
  type Review,
  type SentMessage,
  type SessionSummary,
} from '../bindings';
import { openedWith } from '../screens/agents/conversationFixtures';
import { imageKey } from '../screens/agents/images';

/** A made-up home folder: paths under it show as `~/…`. */
export const STORY_HOME = '/Users/dev';

export interface FakeBackend {
  /** What `list_sessions` returns; omit for none. */
  readonly sessions?: readonly SessionSummary[];
  /** `list_sessions` rejects with this instead. */
  readonly sessionsError?: { kind: 'unavailable' | 'storage'; message: string };
  /** What `installer_status` returns. */
  readonly status?: ConnectionStatus;
  /** `installer_status` rejects with this instead. */
  readonly statusError?: InstallerError;
  /** What `installer_preview` returns. */
  readonly review?: () => Review;
  /** `installer_preview` rejects with this instead. */
  readonly previewError?: InstallerError;
  /** What `installer_confirm` returns. */
  readonly confirm?: () => ConfirmOutcome;
  /** The pinned projects' keys, the first pinned first; pin and unpin change a copy. */
  readonly pins?: readonly string[];
  /** `reveal_transcript` rejects with this instead of selecting the file. */
  readonly revealError?: RevealError;
  /** The requests Nakama holds, for `list_pending_permissions`; omit for none. */
  readonly pendingPermissions?: readonly PendingPermission[];
  /** Commands that never answer, to show a screen while it loads. */
  readonly pending?: readonly string[];
  /**
   * The conversation `open_conversation` sends for each session, by `source:id`; a session not
   * here has an empty one.
   */
  readonly conversations?: Readonly<Record<string, readonly Item[]>>;
  /** What `open_conversation` sends instead of a conversation: any changes, such as unavailable. */
  readonly conversationChanges?: readonly ConversationChange[];
  /**
   * What `conversation_image` returns, by the place's `imageKey`; a place not here is `gone`.
   */
  readonly images?: Readonly<Record<string, ImageData>>;
  /** `open_conversation` rejects with this instead. */
  readonly conversationError?: OpenConversationError;
  /** `messaging_status` rejects with this instead of resolving: Messaging unavailable. */
  readonly messagingError?: MessagingError;
  /** `send_message` rejects with this instead of sending. */
  readonly sendError?: MessagingError;
  /** Each text `send_message` sent, in order. */
  readonly sent?: string[];
  /** What `sent_messages` returns before anything is sent: messages Nakama sent earlier. */
  readonly sentBefore?: readonly SentMessage[];
  /** Each option `answer_question` sent, in order (RPL-5). */
  readonly answers?: string[];
}

/**
 * Stands in for the Tauri backend in a story (its `beforeEach`): the commands the screens call
 * answer with fixtures, and events are mocked, so nothing reaches a real app. Any other command
 * throws, so a screen that starts calling a new one fails its stories until they set it up.
 * Returns the cleanup Storybook runs after the story.
 */
export function fakeBackend(backend: FakeBackend = {}): () => void {
  let pins = [...(backend.pins ?? [])];
  const outbox = [...(backend.sentBefore ?? [])];
  const sessions = [...(backend.sessions ?? [])];
  let held = [...(backend.pendingPermissions ?? [])];
  const decided: DecidedPermission[] = [];
  const pinned = () => pins.map((project) => ({ project, pinned_at: 0 }));
  mockIPC(
    (cmd, args) => {
      if (backend.pending?.includes(cmd)) return new Promise<never>(() => {});
      switch (cmd) {
        case 'list_sessions':
          if (backend.sessionsError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.sessionsError;
          }
          return sessions;
        case 'plugin:path|resolve_directory':
          return STORY_HOME;
        case 'list_pinned_projects':
          return pinned();
        case 'pin_project':
        case 'unpin_project': {
          const project = projectArg(args);
          if (cmd === 'unpin_project') pins = pins.filter((pin) => pin !== project);
          else if (!pins.includes(project)) pins.push(project);
          return pinned();
        }
        case 'mark_session_read':
          markRead(sessions, args);
          return null;
        case 'open_conversation': {
          if (backend.conversationError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.conversationError;
          }
          const { conversation, key } = openArgs(args);
          const items = backend.conversations?.[`${key.source}:${key.id}`] ?? [];
          const changes = backend.conversationChanges ?? openedWith(items);
          // As the backend does: the events follow the open, on their own.
          setTimeout(() => {
            for (const change of changes) {
              void events.conversationChanged.emit({ conversation, change });
            }
          }, 0);
          return null;
        }
        case 'conversation_image': {
          const at = typeof args === 'object' && args !== null && 'at' in args ? args.at : null;
          const found = isImageAt(at) ? backend.images?.[imageKey(at)] : undefined;
          if (!found) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw { kind: 'gone' };
          }
          return found;
        }
        case 'close_conversation':
        case 'open_link':
          return null;
        case 'messaging_status':
          if (backend.messagingError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.messagingError;
          }
          return null;
        case 'send_message': {
          if (backend.sendError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.sendError;
          }
          const text = textArg(args);
          backend.sent?.push(text);
          const message = { text, at_ms: Date.now() };
          outbox.push(message);
          return message;
        }
        case 'sent_messages':
          return outbox;
        case 'reveal_transcript':
          if (backend.revealError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.revealError;
          }
          return null;
        case 'list_pending_permissions':
          return { pending: held, decided };
        case 'list_answered_questions':
          return [];
        case 'answer_question':
          backend.answers?.push(optionArg(args));
          return null;
        case 'decide_permission': {
          const id = typeof args === 'object' && args !== null && 'id' in args ? args.id : null;
          const wait =
            typeof args === 'object' && args !== null && 'wait' in args ? args.wait : null;
          // Held for another wait: the core refuses it.
          const request = held.find((each) => each.id === id && each.wait === wait);
          if (!request) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw { kind: 'not_pending' };
          }
          const choice =
            typeof args === 'object' && args !== null && 'choice' in args && args.choice === 'deny'
              ? 'deny'
              : 'allow';
          held = held.filter((each) => each !== request);
          decided.push({ request, choice });
          return null;
        }
        case 'installer_status':
          if (backend.statusError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.statusError;
          }
          if (!backend.status) throw new Error('fakeBackend: no status given for installer_status');
          return backend.status;
        case 'installer_preview':
          if (backend.previewError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.previewError;
          }
          if (!backend.review)
            throw new Error('fakeBackend: no review given for installer_preview');
          return backend.review();
        case 'installer_confirm':
          if (!backend.confirm)
            throw new Error('fakeBackend: no outcome given for installer_confirm');
          return backend.confirm();
        case 'installer_cancel':
          return null;
        // The popover's window: nothing to take, and its commands do nothing in a story.
        case 'take_destination':
          return null;
        case 'popover_resize':
        case 'popover_open':
        case 'popover_close':
        case 'popover_quit':
          return null;
        default:
          // A command no story set up: fail loudly rather than answer with a made-up value.
          throw new Error(`fakeBackend: unexpected command ${cmd}`);
      }
    },
    { shouldMockEvents: true },
  );
  return clearMocks;
}

/**
 * Marks a session read as the backend does: when `through` reaches its last message, it is no
 * longer Unread, and `sessions_changed` says so.
 */
function markRead(sessions: SessionSummary[], args: unknown): void {
  const { key, through } = markArgs(args);
  const index = sessions.findIndex(
    (session) => session.key.source === key.source && session.key.id === key.id,
  );
  const session = sessions[index];
  if (!session?.unread || through === null || (session.last_message_at ?? 0) > through) return;
  const read = { ...session, unread: false };
  sessions[index] = read;
  void events.sessionsChanged.emit({ sessions: [read] });
}

/** The arguments of `mark_session_read`. */
function markArgs(args: unknown): {
  key: { source: string; id: string };
  through: number | null;
} {
  if (typeof args === 'object' && args !== null && 'key' in args && 'through' in args) {
    const { key, through } = args;
    if (
      typeof key === 'object' &&
      key !== null &&
      'source' in key &&
      'id' in key &&
      typeof key.source === 'string' &&
      typeof key.id === 'string' &&
      (through === null || typeof through === 'number')
    ) {
      return { key: { source: key.source, id: key.id }, through };
    }
  }
  throw new Error('fakeBackend: mark_session_read needs a key and through');
}

/** The arguments of `open_conversation`. */
function openArgs(args: unknown): { conversation: number; key: { source: string; id: string } } {
  if (typeof args === 'object' && args !== null && 'conversation' in args && 'key' in args) {
    const { conversation, key } = args;
    if (
      typeof conversation === 'number' &&
      typeof key === 'object' &&
      key !== null &&
      'source' in key &&
      'id' in key &&
      typeof key.source === 'string' &&
      typeof key.id === 'string'
    ) {
      return { conversation, key: { source: key.source, id: key.id } };
    }
  }
  throw new Error('fakeBackend: open_conversation needs a number and a key');
}

/** The `text` argument of `send_message`. */
function textArg(args: unknown): string {
  if (typeof args === 'object' && args !== null && 'text' in args) {
    const { text } = args;
    if (typeof text === 'string') return text;
  }
  throw new Error('fakeBackend: send_message needs a text');
}

/** The `option` argument of `answer_question`. */
function optionArg(args: unknown): string {
  if (typeof args === 'object' && args !== null && 'option' in args) {
    const { option } = args;
    if (typeof option === 'string') return option;
  }
  throw new Error('fakeBackend: answer_question needs an option');
}

/** Whether `value` is an image's place, as `conversation_image` takes it. */
function isImageAt(value: unknown): value is ImageAt {
  return (
    typeof value === 'object' &&
    value !== null &&
    'line_at' in value &&
    'line_bytes' in value &&
    'block' in value
  );
}

/** The `project` argument of a pin command. */
function projectArg(args: unknown): string {
  if (typeof args === 'object' && args !== null && 'project' in args) {
    const { project } = args;
    if (typeof project === 'string') return project;
  }
  throw new Error('fakeBackend: no project given');
}

/** `session` with every instant in it moved by `deltaUs`. */
function shifted(session: SessionSummary, deltaUs: number): SessionSummary {
  return {
    ...session,
    status_since: session.status_since + deltaUs,
    first_event_at: session.first_event_at + deltaUs,
    last_event_at: session.last_event_at + deltaUs,
    last_message_at: session.last_message_at === null ? null : session.last_message_at + deltaUs,
    attention: session.attention && {
      ...session.attention,
      since: session.attention.since + deltaUs,
    },
    attentions: session.attentions.map((wait) => ({ ...wait, since: wait.since + deltaUs })),
    running_tool: session.running_tool && {
      ...session.running_tool,
      since: session.running_tool.since + deltaUs,
    },
  };
}

/**
 * Moves sessions made for a fixed "now" (`nowMs`) to the real now, so a story shows the same
 * relative times ("4m", "ended 30m ago") whenever it runs, and sessions stay on Home.
 */
export function liveSessions(sessions: readonly SessionSummary[], nowMs: number): SessionSummary[] {
  const deltaUs = (Date.now() - nowMs) * 1000;
  return sessions.map((session) => shifted(session, deltaUs));
}
