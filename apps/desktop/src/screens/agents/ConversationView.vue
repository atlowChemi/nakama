<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import VirtualFeed from '@nakama/ui/conversation/VirtualFeed.vue';
import { computed, toRef } from 'vue';

import type { Item, SessionSummary } from '../../bindings';
import { offersComposer } from './composer';
import { CONVERSATION_TEXT, unavailableText } from './conversation';
import ConversationItem from './ConversationItem.vue';
import { askedAtTheEnd, askerText, isPendingQuestion, pendingAsks } from './pending';
import PendingAskCard from './PendingAskCard.vue';
import SessionComposer from './SessionComposer.vue';
import { useConversation } from './useConversation';

const props = defineProps<{
  /** The open session. Its conversation is read from its transcript while this shows. */
  session: SessionSummary;
}>();

const conversation = useConversation(toRef(props, 'session'));
const { number, feed, state, error, expanded, setExpanded, openLink } = conversation;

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

/** What the session waits on you for, oldest first: none unless it needs you (CNV-5). */
const asks = computed(() => pendingAsks(props.session));
/** The main agent waits on a question the transcript shows too: it is asked at the end only. */
const askedBelow = computed(() => askedAtTheEnd(props.session));
const launcher = computed(() => props.session.launcher?.name.trim() || null);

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
  <div class="conversation" data-test="conversation">
    <EmptyState
      v-if="block"
      class="conversation-block"
      :title="block.title"
      :hint="block.hint"
      tone="plain"
      role="status"
      data-test="conversation-block"
    />
    <p
      v-else-if="reading"
      class="conversation-reading"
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
            :asked-below="askedBelow && isPendingQuestion(state.items[index])"
            @update:expanded="setExpanded(state.items[index].id, $event)"
            @open-link="openLink"
          />
        </template>
      </VirtualFeed>
    </template>
    <!-- After the conversation, whatever shows above: it comes and goes with the session's
         attention, and stays in sight while the feed is scrolled up. -->
    <section
      v-if="asks.length > 0"
      class="conversation-pending"
      aria-label="Waiting for you"
      data-test="conversation-pending"
    >
      <PendingAskCard
        v-for="ask in asks"
        :key="ask.id"
        :ask
        :asker="askerText(ask, session)"
        :launcher
      />
    </section>
    <SessionComposer
      v-if="offersComposer(session)"
      :session
      :items="composerItems"
      :queued
      :loaded="state.loaded"
      :unreadable="state.unavailable !== null"
    />
  </div>
</template>

<style scoped>
/* At most half the pane, so the conversation keeps the rest; a long ask scrolls. */
.conversation-pending {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 8px;
  max-height: 50%;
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
  margin: auto;
  color: var(--color-muted);
  font-size: var(--text-sm);
}

.conversation-stale {
  margin: 0;
  padding: 8px 12px;
  border: 1px solid var(--color-amber-border);
  border-radius: var(--radius-sm);
  background: var(--color-amber-bg);
  font-size: var(--text-sm);
}

.conversation-feed {
  flex: 1;
  min-height: 0;
}
</style>
