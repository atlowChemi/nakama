// Type tests for the generated types (PRD 02 AC-4), checked by `pnpm check`. Nothing here runs:
// a wrong type fails the type check.

import type { Batch, EventBody, SessionEvent, Timestamp, ToolOutcome } from '../src/index.ts';

type Equal<A, B> =
  (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
type Expect<T extends true> = T;

/** The envelope fields: everything on a session event except its `body`. */
type Envelope = Omit<SessionEvent, 'body'>;

export type Tests = [
  // The envelope keeps every field; flattening the body would have dropped or merged them.
  Expect<
    Equal<
      keyof Envelope,
      | 'schema_version'
      | 'id'
      | 'timestamp_us'
      | 'session'
      | 'tool'
      | 'pid'
      | 'cwd'
      | 'parent_session'
      | 'inbox_socket'
    >
  >,
  // The body is the nested union, one branch per kind.
  Expect<Equal<SessionEvent['body'], EventBody>>,
  Expect<
    Equal<
      EventBody['kind'],
      | 'session.started'
      | 'session.updated'
      | 'session.ended'
      | 'turn.started'
      | 'tool.started'
      | 'tool.finished'
      | 'attention.requested'
      | 'attention.resolved'
      | 'turn.finished'
      | 'turn.failed'
    >
  >,
  // Microsecond timestamps are plain numbers, as `JSON.parse` returns them, not `bigint`.
  Expect<Equal<Timestamp, number>>,
];

/** A session event with both the envelope and a body, as it arrives on the wire. */
export const event = {
  schema_version: 1,
  id: 'event-1',
  timestamp_us: 1_795_000_000_123_456,
  session: { source: 'claude-code', id: 'session-1' },
  tool: { kind: 'claude_code' },
  pid: 4242,
  body: { kind: 'tool.finished', tool_name: 'Bash', outcome: 'succeeded' },
} satisfies SessionEvent;

export const batch = { messages: [{ type: 'session_event', ...event }] } satisfies Batch;

/** Narrowing on `kind` reaches the body's own fields. */
export function outcomeOf(body: EventBody): ToolOutcome | undefined {
  return body.kind === 'tool.finished' ? body.outcome : undefined;
}

// An event without a body, or with an unknown kind, does not type-check.
// @ts-expect-error `body` is required
export const noBody: SessionEvent = { ...event, body: undefined };
// @ts-expect-error `turn.paused` is not a kind
export const unknownKind: SessionEvent = { ...event, body: { kind: 'turn.paused' } };
