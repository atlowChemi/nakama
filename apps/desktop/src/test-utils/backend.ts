import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';

import type { ConfirmOutcome, InstallerError, Review, SessionSummary } from '../bindings';

/** A made-up home folder: paths under it show as `~/…`. */
export const STORY_HOME = '/Users/dev';

export interface FakeBackend {
  /** What `list_sessions` returns; omit for none. */
  readonly sessions?: readonly SessionSummary[];
  /** `list_sessions` rejects with this instead. */
  readonly sessionsError?: { kind: 'unavailable' | 'storage'; message: string };
  /** What `installer_preview` returns. */
  readonly review?: () => Review;
  /** `installer_preview` rejects with this instead. */
  readonly previewError?: InstallerError;
  /** What `installer_confirm` returns. */
  readonly confirm?: () => ConfirmOutcome;
  /** Commands that never answer, to show a screen while it loads. */
  readonly pending?: readonly string[];
}

/**
 * Stands in for the Tauri backend in a story (its `beforeEach`): the commands the screens call
 * answer with fixtures, and events are mocked, so nothing reaches a real app. Returns the cleanup
 * Storybook runs after the story.
 */
export function fakeBackend(backend: FakeBackend = {}): () => void {
  mockIPC(
    (cmd) => {
      if (backend.pending?.includes(cmd)) return new Promise<never>(() => {});
      switch (cmd) {
        case 'list_sessions':
          if (backend.sessionsError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.sessionsError;
          }
          return backend.sessions ?? [];
        case 'plugin:path|resolve_directory':
          return STORY_HOME;
        case 'installer_preview':
          if (backend.previewError) {
            // oxlint-disable-next-line typescript/only-throw-error -- the command rejects with it
            throw backend.previewError;
          }
          return backend.review?.() ?? null;
        case 'installer_confirm':
          return backend.confirm?.() ?? null;
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
  return clearMocks;
}

/** `session` with every instant in it moved by `deltaUs`. */
function shifted(session: SessionSummary, deltaUs: number): SessionSummary {
  return {
    ...session,
    status_since: session.status_since + deltaUs,
    first_event_at: session.first_event_at + deltaUs,
    last_event_at: session.last_event_at + deltaUs,
    attention: session.attention && {
      ...session.attention,
      since: session.attention.since + deltaUs,
    },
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
