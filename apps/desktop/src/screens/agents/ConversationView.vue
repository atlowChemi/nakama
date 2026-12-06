<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import ImageViewer from '@nakama/ui/conversation/ImageViewer.vue';
import VirtualFeed from '@nakama/ui/conversation/VirtualFeed.vue';
import { computed, toRef, useTemplateRef, watch } from 'vue';

import type { Item, PermissionChoice, SessionSummary } from '../../bindings';
import { decidableId, type PermissionReply } from '../../replies/permissions';
import type { QuestionReply } from '../../replies/questions';
import { useAnswers } from '../../replies/useAnswers';
import { usePermissions } from '../../replies/usePermissions';
import { offersComposer } from './composer';
import { CONVERSATION_TEXT, unavailableText } from './conversation';
import ConversationItem from './ConversationItem.vue';
import type { ConversationPlan } from './details';
import { askedAtTheEnd, askerText, type PendingAsk } from './pending';
import PendingAskCard from './PendingAskCard.vue';
import SessionComposer from './SessionComposer.vue';
import { useConversation } from './useConversation';
import { provideImageViewer } from './useConversationImages';
import { usePendingAsks } from './usePendingAsks';

const props = defineProps<{
  /** The open session. Its conversation is read from its transcript while this shows. */
  session: SessionSummary;
}>();

const emit = defineEmits<{
  /**
   * The plan as the transcript leaves it, once it is all read, with when it changed; null until
   * then, when the transcript has none, and when it cannot be read. The details rail shows it when
   * it is newer than the plan the hooks reported, which misses what ran while Nakama was not
   * running.
   */
  plan: [plan: ConversationPlan | null];
}>();

const conversation = useConversation(toRef(props, 'session'));
const { number, feed, state, error, expanded, setExpanded, openLink } = conversation;

const plan = computed((): ConversationPlan | null => {
  const meta = state.value.meta;
  if (!state.value.loaded || state.value.unavailable || !meta?.plan) return null;
  return { plan: meta.plan, atMs: meta.plan_at_ms ?? null };
});
watch(plan, (current) => emit('plan', current), { immediate: true });

/** The block shown in place of the feed, when there are no items to show. */
const block = computed(() => {
  if (error.value) return error.value;
  if (state.value.items.length > 0) return null;
  if (state.value.unavailable) return unavailableText(state.value.unavailable);
  return state.value.loaded ? CONVERSATION_TEXT.empty : null;
});

/** The last items handed to the composer, and what they were copied from. */
let copied: { keys: readonly string[]; from: readonly Item[]; items: readonly Item[] } | null =
  null;

/**
 * The items, for the composer, which finds the messages sent from here among them. The feed reads
 * `state.items` in place, but the composer needs a new array to see a change: it gets one when an
 * item is added (`keys` changes) or the conversation is read again, not on every event.
 */
const composerItems = computed(() => {
  const { keys, items } = state.value;
  if (copied?.keys !== keys || copied.from !== items) {
    copied = { keys, from: items, items: [...items] };
  }
  return copied.items;
});

/** The prompts waiting in the session's queue, for the composer's Waiting state. */
const queued = computed(() => state.value.meta?.queued ?? []);

const root = useTemplateRef<HTMLElement>('root');
const pendingSection = useTemplateRef<HTMLElement>('pending');

/** Where focus goes when what had it went: the feed, else the conversation. */
function feedFocus(): HTMLElement | null {
  return (
    root.value?.querySelector<HTMLElement>('[data-test="conversation-feed"] [tabindex="0"]') ??
    root.value ??
    null
  );
}

/*
 * Answering the waits in place (PRD 09 FR-6, FR-14), as Home and the popover do: Allow once and
 * Deny on a permission Nakama holds (RPL-2b); an end-of-turn question's options, sent to the
 * session as a message (RPL-5); and the options of an `AskUserQuestion` call Nakama holds, or the
 * user's own words ("Other"), sent through its hook (Q84). Every window shares one state through
 * the backend.
 */
const permissions = usePermissions();
const answers = useAnswers(permissions.pending);

/**
 * What the session waits on you for, oldest first: none unless it needs you (CNV-5). A card's
 * controls follow its reply, which can change before the session does.
 */
const asks = usePendingAsks(toRef(props, 'session'), pendingSection, feedFocus, (ask) =>
  JSON.stringify([replyOf(ask) ?? null, answerOf(ask) ?? null]),
);
/**
 * An image shown larger (CNV-8): one view, outside the feed, so a row the feed drops leaves it
 * open. It moves among the images of the message it was opened from. Closed, focus goes back to
 * the thumbnail of the image shown, or to the feed when that is gone.
 */
const viewer = provideImageViewer(toRef(props, 'session'), feedFocus);
/** The questions the transcript shows that a card at the end asks too: asked there only. */
const askedBelow = computed(() => askedAtTheEnd(props.session, state.value.items));
const launcher = computed(() => props.session.launcher?.name.trim() || null);

function replyOf(ask: PendingAsk): PermissionReply | undefined {
  return ask.kind === 'permission' ? permissions.replyOf(ask) : undefined;
}

function answerOf(ask: PendingAsk): QuestionReply | undefined {
  return ask.kind === 'question' ? answers.replyOf(ask) : undefined;
}

function decide(ask: PendingAsk, choice: PermissionChoice): void {
  if (ask.kind !== 'permission') return;
  const id = decidableId(permissions.replyOf(ask));
  if (id !== null) void permissions.decide(ask, id, choice);
}

function answer(ask: PendingAsk, option: string): void {
  if (ask.kind === 'question') void answers.answer(ask, option);
}

function answerInWords(ask: PendingAsk, text: string): void {
  if (ask.kind === 'question') void answers.answerInWords(ask, text);
}

/** Still reading, with nothing to show yet. */
const reading = computed(
  () =>
    !block.value && state.value.items.length === 0 && !state.value.loaded && number.value !== null,
);
</script>

<template>
  <!-- The open session's conversation (PRD 08 FR-5 to FR-8): its items as they are written, in a
       feed that follows the bottom until scrolled up. When the transcript cannot be read, a block
       says so, and what was read before stays. -->
  <div ref="root" class="conversation" tabindex="-1" data-test="conversation">
    <EmptyState
      v-if="block"
      class="conversation-block conversation-column"
      :title="block.title"
      :hint="block.hint"
      tone="plain"
      role="status"
      data-test="conversation-block"
    />
    <p
      v-else-if="reading"
      class="conversation-reading conversation-column"
      role="status"
      data-test="conversation-reading"
    >
      {{ CONVERSATION_TEXT.loading }}
    </p>
    <template v-else>
      <p
        v-if="state.unavailable"
        class="conversation-stale"
        role="status"
        data-test="conversation-stale"
      >
        {{ CONVERSATION_TEXT.stale }}
      </p>
      <!-- Keyed by the conversation shown: another session starts at the bottom, and the same one
           opened again when the window shows keeps the reader's place. A reset (the transcript
           rewritten) empties the items and reads them again, so the feed follows the bottom
           afterwards too: the place the reader was at may be gone. -->
      <VirtualFeed
        :key="feed"
        class="conversation-feed"
        :keys="state.keys"
        label="Conversation"
        :busy="!state.loaded"
        data-test="conversation-feed"
      >
        <template #default="{ index }">
          <ConversationItem
            v-if="state.items[index]"
            :item="state.items[index]"
            :expanded="expanded(state.items[index].id)"
            :asked-below="askedBelow.has(state.items[index].id)"
            @update:expanded="setExpanded(state.items[index].id, $event)"
            @open-link="openLink"
          />
        </template>
      </VirtualFeed>
    </template>
    <!-- After the conversation, whatever shows above: it comes and goes with the session's
         attention, and stays in sight while the feed is scrolled up. In a short pane it scrolls,
         so it takes focus itself: the keyboard reaches it even when no card has a control (a
         request Nakama does not hold, a held message). -->
    <section
      v-if="asks.length > 0"
      ref="pending"
      class="conversation-pending conversation-column"
      tabindex="0"
      aria-label="Waiting for you"
      data-test="conversation-pending"
    >
      <PendingAskCard
        v-for="ask in asks"
        :key="ask.id"
        :ask
        :asker="askerText(ask, session)"
        :launcher
        :reply="replyOf(ask)"
        :answer="answerOf(ask)"
        @decide="decide(ask, $event)"
        @answer="answer(ask, $event)"
        @answer-in-words="answerInWords(ask, $event)"
      />
    </section>
    <SessionComposer
      v-if="offersComposer(session)"
      class="conversation-column"
      :session
      :items="composerItems"
      :queued
      :loaded="state.loaded"
      :unreadable="state.unavailable !== null"
    />
    <ImageViewer
      :images="viewer.images.value"
      :index="viewer.index.value"
      @update:index="viewer.show"
      @close="viewer.closed"
    />
  </div>
</template>

<style scoped>
/*
 * CNV-7: what the conversation says sits in a centred column about 760 px wide, with a gutter on
 * each side; the feed scrolls from edge to edge, its items in the same column.
 */
.conversation {
  --conversation-column: calc(760px + 2 * var(--conversation-gutter));
  --conversation-gutter: 24px;
}

.conversation-column {
  box-sizing: border-box;
  width: 100%;
  max-width: var(--conversation-column);
  margin-inline: auto;
  padding-inline: var(--conversation-gutter);
}

/*
 * At most half the pane, so the conversation keeps the rest; a long ask scrolls. In a short pane
 * it gives way before the feed does, and scrolls.
 */
.conversation-pending {
  display: flex;
  flex: 0 1 auto;
  flex-direction: column;
  gap: 8px;
  max-height: 50%;
  min-height: 0;
  overflow-y: auto;
}

.conversation {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
}

.conversation-block {
  flex: 1;
  justify-content: center;
}

.conversation-reading {
  margin-block: auto;
  text-align: center;
  color: var(--color-muted);
  font-size: var(--text-sm);
}

/* In the column, inside its gutters. */
.conversation-stale {
  box-sizing: border-box;
  width: calc(100% - 2 * var(--conversation-gutter));
  max-width: 760px;
  margin: 12px auto 0;
  padding: 8px 12px;
  border: 1px solid var(--color-amber-border);
  border-radius: var(--radius-sm);
  background: var(--color-amber-bg);
  font-size: var(--text-sm);
}

/* The feed keeps room for a few items, whatever follows it: the waits and the composer. */
.conversation-feed {
  --feed-column: var(--conversation-column);
  --feed-gutter: var(--conversation-gutter);

  flex: 1;
  min-height: 160px;
}
</style>
