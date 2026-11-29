<script setup lang="ts">
import { onMounted, useTemplateRef } from 'vue';

import type { ConnectionStatus } from '../../bindings';
import { countsLabel, countsText, purposeText } from './review';
import { useReview } from './useReview';

const emit = defineEmits<{
  /** The user kept Claude Code connected. */
  cancel: [];
  /** Disconnect wrote the files. */
  disconnected: [status: ConnectionStatus];
}>();

const { review, loading, confirming, error, changed, retry, submit, cancel } = useReview(
  'disconnect',
  { onApplied: (status) => emit('disconnected', status) },
);

const keep = useTemplateRef<HTMLButtonElement>('keep');
onMounted(() => keep.value?.focus());

function leave(): void {
  cancel();
  emit('cancel');
}
</script>

<template>
  <div class="scrim" data-test="disconnect-scrim" @click.self="leave">
    <div
      class="dialog"
      role="alertdialog"
      aria-modal="true"
      aria-labelledby="disconnect-title"
      aria-describedby="disconnect-desc"
      data-test="disconnect-dialog"
      @keydown.esc="leave"
    >
      <h2 id="disconnect-title">Disconnect Claude Code?</h2>
      <p id="disconnect-desc" class="dialog-text">
        Nakama removes exactly the entries it added, and its guard script. Your own hooks and
        settings stay as they are. Sessions stop reporting to Nakama from their next event.
      </p>

      <p v-if="loading" class="dialog-text" role="status">Reading your Claude Code settings…</p>
      <div v-if="error" class="dialog-error" role="alert" data-test="error">
        <p>{{ error.message }}</p>
        <button v-if="error.kind !== 'unavailable'" type="button" class="btn" @click="retry">
          Try again
        </button>
      </div>
      <p v-if="changed" class="dialog-text" role="status" data-test="changed">
        A file changed since this preview, so nothing was written. Check the list again.
      </p>

      <template v-if="review && !loading">
        <p v-if="review.files.length === 0" class="dialog-text" data-test="nothing">
          Nothing of Nakama’s is installed. There is nothing to remove.
        </p>
        <ul v-else class="dialog-files" aria-label="Files Disconnect changes">
          <li v-for="file in review.files" :key="file.path" data-test="disconnect-file">
            <span class="mono dialog-path">{{ file.path }}</span>
            <span class="dialog-meta">
              {{ purposeText(file) }} ·
              <span class="tabular" aria-hidden="true">{{
                countsText(file.added, file.removed)
              }}</span>
              <span class="visually-hidden">{{ countsLabel(file.added, file.removed) }}</span>
            </span>
          </li>
        </ul>
      </template>

      <div class="dialog-actions">
        <button ref="keep" type="button" class="btn" data-test="cancel" @click="leave">
          {{ review && review.files.length === 0 ? 'Close' : 'Cancel' }}
        </button>
        <button
          v-if="!review || review.files.length > 0"
          type="button"
          class="btn btn-primary"
          data-test="disconnect"
          :disabled="!review || loading || confirming"
          @click="submit"
        >
          {{ confirming ? 'Disconnecting…' : 'Disconnect' }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.scrim {
  position: fixed;
  inset: 0;
  z-index: 10;
  display: grid;
  place-items: center;
  padding: 16px;
  background: color-mix(in srgb, var(--color-bg) 75%, transparent);
}

.dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
  width: min(480px, 100%);
  padding: 20px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.dialog-text {
  color: var(--color-muted);
  font-size: var(--text-sm);
}

.dialog-error {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  font-size: var(--text-sm);
}

.dialog-files {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.dialog-files li {
  display: flex;
  flex-direction: column;
  padding: 8px 12px;
  border-radius: var(--radius-sm);
  background: var(--color-surface-2);
}

.dialog-path {
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  overflow-wrap: anywhere;
}

.dialog-meta {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.dialog-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
}
</style>
