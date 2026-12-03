<script setup lang="ts">
import type { MessageTone } from './conversation';

withDefaults(
  defineProps<{
    /** Who wrote it, as its heading: "You", "Message from another session", "Claude". */
    author: string;
    /** The user's own words are set apart from everyone else's. */
    tone?: MessageTone;
    /** A small mark after the author, such as "Sent from Nakama". */
    mark?: string | null;
    /** When it was written, in words. */
    time?: string | null;
    /** The time as an ISO date, for `<time datetime>`. */
    datetime?: string | null;
  }>(),
  { tone: 'other', mark: null, time: null, datetime: null },
);

defineSlots<{
  /** The message itself: plain text or rendered markdown. */
  default(): unknown;
}>();
</script>

<template>
  <!-- A message in a conversation: who wrote it, then what. The user's own prompts sit on a
       tinted card; other senders on a plain one. Other attributes (data-test) go to the card. -->
  <article class="message-card" :class="`message-card--${tone}`">
    <header class="message-card-head">
      <span class="message-card-author">{{ author }}</span>
      <span v-if="mark" class="message-card-mark">{{ mark }}</span>
      <time v-if="time" class="message-card-time" :datetime="datetime ?? undefined">{{
        time
      }}</time>
    </header>
    <div class="message-card-body"><slot /></div>
  </article>
</template>

<style scoped>
.message-card {
  min-width: 0;
  padding: 10px 14px 12px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
}

.message-card--own {
  border-color: transparent;
  background: var(--color-surface-2);
}

.message-card-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 4px 8px;
  margin-block-end: 4px;
  font-size: var(--text-xs);
}

.message-card-author {
  color: var(--color-text);
  font-weight: var(--weight-semibold);
}

.message-card-mark {
  padding: 1px 6px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-full);
  color: var(--color-muted);
}

.message-card-time {
  margin-inline-start: auto;
  color: var(--color-muted);
  font-variant-numeric: tabular-nums;
}

.message-card-body {
  min-width: 0;
  color: var(--color-text);
  font-size: var(--text-base);
  line-height: var(--leading-body);
  overflow-wrap: anywhere;
}
</style>
