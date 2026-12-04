<script setup lang="ts">
import Composer from '@nakama/ui/conversation/Composer.vue';
import MessageCard from '@nakama/ui/conversation/MessageCard.vue';
import { computed, toRef } from 'vue';

import type { Item, QueuedPrompt, SessionSummary } from '../../bindings';
import { COMPOSER_TEXT } from './composer';
import { useComposer } from './useComposer';

const props = defineProps<{
  /** The open session, which messages go to. */
  session: SessionSummary;
  /** The open conversation's items, where a sent message shows once delivered. */
  items: readonly Item[];
  /** The prompts waiting in the session's queue. */
  queued: readonly QueuedPrompt[];
  /** The conversation has been read once. */
  loaded: boolean;
  /** The transcript cannot be read right now. */
  unreadable: boolean;
}>();

const { draft, sending, unavailable, note, pending, status, send } = useComposer(
  toRef(props, 'session'),
  toRef(props, 'items'),
  toRef(props, 'queued'),
  computed(() => ({ loaded: props.loaded, unreadable: props.unreadable })),
);
</script>

<template>
  <!-- RPL-4: the messages sent from here that the conversation does not show yet, each with its
       delivery state, then the composer. A delivered message leaves this list: the conversation
       shows it, marked "Sent from Nakama". -->
  <section class="session-composer" aria-label="Message the session" data-test="session-composer">
    <ol v-if="pending.length > 0" class="session-composer-pending" data-test="composer-pending">
      <li v-for="message in pending" :key="message.id" :data-delivery="message.delivery">
        <MessageCard author="You" tone="own" :mark="COMPOSER_TEXT.mark">
          <p class="session-composer-text">{{ message.text }}</p>
          <p
            class="session-composer-delivery"
            :class="{
              'session-composer-delivery--failed':
                message.delivery === 'not_delivered' || message.delivery === 'unchecked',
            }"
            data-test="composer-delivery"
          >
            {{ message.label }}
          </p>
        </MessageCard>
      </li>
    </ol>
    <Composer
      v-model="draft"
      :label="COMPOSER_TEXT.label"
      :helper="COMPOSER_TEXT.helper"
      :send-label="COMPOSER_TEXT.send"
      :busy-label="COMPOSER_TEXT.sending"
      :busy="sending"
      :note
      :status
      :unavailable
      @send="send"
    />
  </section>
</template>

<style scoped>
.session-composer {
  display: flex;
  flex: none;
  flex-direction: column;
  gap: 8px;
}

.session-composer-pending {
  display: flex;
  flex-direction: column;
  gap: 8px;
  max-height: 30vh;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}

.session-composer-text {
  margin: 0;
  white-space: pre-wrap;
}

.session-composer-delivery {
  margin: 4px 0 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.session-composer-delivery--failed {
  color: var(--color-amber);
}
</style>
