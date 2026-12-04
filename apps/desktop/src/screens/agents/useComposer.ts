import { computed, onScopeDispose, type Ref, ref, watch } from 'vue';

import {
  commands,
  type Item,
  type MessagingError,
  type QueuedPrompt,
  type SentMessage,
  type SessionSummary,
} from '../../bindings';
import { type Delivery, deliveries, MATCH_SKEW_MS } from '../../replies/delivery';
import { sessionId } from '../../sessions/useSessions';
import {
  COMPOSER_TEXT,
  DELIVERY_TEXT,
  FOLLOW_BACK_MS,
  isLive,
  isMessagingError,
  makesUnavailable,
  MAX_MESSAGE_CHARS,
  mayHaveArrived,
  notLiveReason,
  UNCHECKED_TEXT,
  unavailableReason,
  waitsOnQuestion,
} from './composer';

/** A message sent to the session, with where it is now. */
export interface ShownMessage {
  readonly id: number;
  readonly text: string;
  /** Where it is, or `unchecked` while the transcript cannot be read. */
  readonly delivery: Delivery | 'unchecked';
  /** The delivery, in words. */
  readonly label: string;
}

/** How the open conversation reads now, for checking delivery. */
export interface Reading {
  /** Every line written so far has been read once. */
  readonly loaded: boolean;
  /** The transcript cannot be read right now. */
  readonly unreadable: boolean;
}

export interface Composer {
  /** The text being written. */
  readonly draft: Ref<string>;
  /** A message is on its way to the session's inbox. */
  readonly sending: Readonly<Ref<boolean>>;
  /** Why the session cannot be messaged, as a block; null while it can. */
  readonly unavailable: Readonly<Ref<{ title: string; reason: string } | null>>;
  /** A line about the next message: it is too long, the last one failed, or it will wait. */
  readonly note: Readonly<Ref<string | null>>;
  /** The messages sent that the conversation does not show yet, oldest first. */
  readonly pending: Readonly<Ref<readonly ShownMessage[]>>;
  /** The newest message's delivery, in words, for a live region; null before any. */
  readonly status: Readonly<Ref<string | null>>;
  /** Sends the draft, when there is one and the session can be messaged. */
  readonly send: () => Promise<void>;
}

/** How often the delivery states are read again, so Not delivered shows without new lines. */
const TICK_MS = 15_000;

/**
 * How soon a composer that a failed send made unavailable checks the inbox again: a one-off
 * failure (a refused connection, say) should not wait for the session's next event.
 */
export const RECHECK_MS = 5_000;

interface Outgoing {
  readonly id: number;
  readonly text: string;
  readonly atMs: number;
}

function messagingError(cause: unknown): MessagingError {
  return isMessagingError(cause) ? cause : { kind: 'failed', message: String(cause) };
}

/** What a send that did not reach the backend says (an IPC failure): nothing was sent. */
const NOT_POSTED_TEXT = 'Nakama could not post the message. Try again.';

/** Whether `message` is the record `sent`: the same text, sent at about the same time. */
function sameMessage(message: Outgoing, sent: SentMessage): boolean {
  return message.text === sent.text && Math.abs(message.atMs - sent.at_ms) <= MATCH_SKEW_MS;
}

/**
 * The composer of the open `session`'s conversation (RPL-4): checks that the session can be
 * messaged (FR-13), sends the draft through `send_message`, and follows each message sent to the
 * session in the last hour in the conversation's `items` and `queued` prompts (FR-10). The
 * backend keeps what Nakama sent, so leaving the conversation and coming back follows the same
 * messages. Call it in a component's setup.
 */
export function useComposer(
  session: Readonly<Ref<SessionSummary>>,
  items: Readonly<Ref<readonly Item[]>>,
  queued: Readonly<Ref<readonly QueuedPrompt[]>>,
  reading: Readonly<Ref<Reading>>,
): Composer {
  const draft = ref('');
  const sending = ref(false);
  const error = ref<MessagingError | null>(null);
  const failure = ref<string | null>(null);
  const outgoing = ref<Outgoing[]>([]);
  const now = ref(Date.now());
  let lastId = 0;
  let checks = 0;
  let loads = 0;

  const key = computed(() => sessionId(session.value.key));
  const live = computed(() => isLive(session.value));

  function keep(text: string, atMs: number): void {
    lastId += 1;
    outgoing.value = [...outgoing.value, { id: lastId, text, atMs }];
  }

  async function check(): Promise<void> {
    checks += 1;
    const asked = checks;
    if (!live.value) {
      error.value = { kind: 'not_live' };
      return;
    }
    try {
      await commands.messagingStatus(session.value.key);
      if (asked === checks) error.value = null;
    } catch (cause) {
      if (asked === checks) error.value = messagingError(cause);
    }
  }

  /** Follows what Nakama sent to the session lately, with anything sent from here meanwhile. */
  async function load(): Promise<void> {
    loads += 1;
    const asked = loads;
    const since = Date.now() - FOLLOW_BACK_MS;
    try {
      const sent = await commands.sentMessages(session.value.key);
      if (asked !== loads) return;
      const recent = sent.filter((message) => message.at_ms >= since);
      const local = outgoing.value.filter(
        (message) => !recent.some((record) => sameMessage(message, record)),
      );
      const followed = recent.map((message) => {
        lastId += 1;
        return { id: lastId, text: message.text, atMs: message.at_ms };
      });
      outgoing.value = [...followed, ...local].toSorted((a, b) => a.atMs - b.atMs);
    } catch {
      // Nothing to follow: the composer still sends.
    }
  }

  watch(
    [key, live],
    ([next], [previous]) => {
      if (next !== previous) {
        outgoing.value = [];
        draft.value = '';
        failure.value = null;
        void load();
      }
      void check();
    },
    { immediate: true },
  );
  // A session that could not be messaged may report its inbox with its next event.
  watch(
    () => session.value.last_event_at,
    () => {
      if (error.value) void check();
    },
  );

  const timer = setInterval(() => {
    if (outgoing.value.length > 0) now.value = Date.now();
  }, TICK_MS);
  let recheck: ReturnType<typeof setTimeout> | undefined;
  /** Checks the inbox again in {@link RECHECK_MS}, once. */
  function recheckSoon(): void {
    clearTimeout(recheck);
    recheck = setTimeout(() => void check(), RECHECK_MS);
  }
  onScopeDispose(() => {
    clearInterval(timer);
    clearTimeout(recheck);
  });

  const tooLong = computed(() => draft.value.length > MAX_MESSAGE_CHARS);

  async function send(): Promise<void> {
    const text = draft.value;
    if (text.trim() === '' || tooLong.value || sending.value || error.value) return;
    const target = session.value.key;
    const sentTo = key.value;
    const startedAt = Date.now();
    sending.value = true;
    failure.value = null;
    try {
      const sent = await commands.sendMessage(target, text);
      if (key.value !== sentTo) return;
      keep(sent.text, sent.at_ms);
      if (draft.value === text) draft.value = '';
    } catch (cause) {
      if (key.value !== sentTo) return;
      if (!isMessagingError(cause)) {
        // Not the backend's answer (the call itself failed): nothing was sent, so the text
        // stays and the session stays messageable.
        failure.value = NOT_POSTED_TEXT;
        return;
      }
      const failed = cause;
      if (mayHaveArrived(failed)) {
        // The backend kept its record: follow it as sent, and say it may not have arrived.
        keep(text, startedAt);
        if (draft.value === text) draft.value = '';
        failure.value = COMPOSER_TEXT.uncertain;
      } else if (makesUnavailable(failed)) {
        error.value = failed;
        recheckSoon();
      } else {
        failure.value = unavailableReason(failed);
      }
    } finally {
      sending.value = false;
    }
  }

  const states = computed(() => deliveries(outgoing.value, items.value, queued.value, now.value));
  const shown = computed<ShownMessage[]>(() =>
    outgoing.value.map((message, at) => {
      const found = states.value[at] ?? 'sent';
      // Without the transcript, only a message already seen there is known.
      const delivery = reading.value.unreadable && found !== 'delivered' ? 'unchecked' : found;
      const label = delivery === 'unchecked' ? UNCHECKED_TEXT : DELIVERY_TEXT[delivery];
      return { id: message.id, text: message.text, delivery, label };
    }),
  );

  return {
    draft,
    sending,
    unavailable: computed(() => {
      if (!error.value) return null;
      const reason =
        error.value.kind === 'not_live'
          ? notLiveReason(session.value)
          : unavailableReason(error.value);
      return { title: COMPOSER_TEXT.unavailable, reason };
    }),
    note: computed(() => {
      if (tooLong.value) return COMPOSER_TEXT.tooLong;
      return failure.value ?? (waitsOnQuestion(session.value) ? COMPOSER_TEXT.question : null);
    }),
    // Until the conversation is read once, a message already delivered would show as sent.
    pending: computed(() =>
      reading.value.loaded || reading.value.unreadable
        ? shown.value.filter((message) => message.delivery !== 'delivered')
        : [],
    ),
    status: computed(() => shown.value.at(-1)?.label ?? null),
    send,
  };
}
