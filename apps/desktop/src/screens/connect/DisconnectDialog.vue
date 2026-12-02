<script setup lang="ts">
import { onMounted, useTemplateRef } from 'vue';

import type { ConnectionStatus } from '../../bindings';
import DevBuildWarning from './DevBuildWarning.vue';
import DiffView from './DiffView.vue';
import { countsLabel, countsText, purposeText } from './review';
import { useExpanded } from './selection';
import { reviewScope, useReview } from './useReview';

const emit = defineEmits<{
  /** The user kept Claude Code connected. */
  cancel: [];
  /** Disconnect wrote the files. */
  disconnected: [status: ConnectionStatus];
  /** A confirm started (true) or settled (false); the dialog cannot close meanwhile. */
  busy: [confirming: boolean];
}>();

const { review, loading, confirming, error, changed, retry, submit, cancel } = useReview(
  'disconnect',
  {
    onApplied: (status) => emit('disconnected', status),
    onConfirming: (busy) => emit('busy', busy),
  },
);
const { isOpen, toggle } = useExpanded();

const keep = useTemplateRef<HTMLButtonElement>('keep');
onMounted(() => keep.value?.focus());

/** Closes without disconnecting; does nothing while a confirm runs, so its outcome is shown. */
function leave(): void {
  if (cancel()) emit('cancel');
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

      <!-- Always present, so screen readers hear what appears in it. -->
      <div role="status" class="dialog-live" data-test="live">
        <p v-if="loading" class="dialog-text">Reading your Claude Code settings…</p>
        <p v-else-if="confirming" class="visually-hidden">Disconnecting…</p>
        <p v-if="changed" class="dialog-text" data-test="changed">
          A file changed since this preview, so nothing was written. Check the changes again.
        </p>
      </div>
      <div v-if="error" class="dialog-error" role="alert" data-test="error">
        <p>{{ error.message }}</p>
        <button v-if="error.kind !== 'unavailable'" type="button" class="btn" @click="retry">
          Try again
        </button>
      </div>

      <template v-if="review && !loading">
        <DevBuildWarning
          v-if="review.dev_warning"
          action="disconnect"
          :warning="review.dev_warning"
          :heading-level="3"
        />
        <p v-if="reviewScope(review) === 'nothing'" class="dialog-text" data-test="nothing">
          Nothing of Nakama’s is installed. There is nothing to remove.
        </p>
        <p v-else-if="reviewScope(review) === 'markers'" class="dialog-text" data-test="markers">
          Nakama’s hooks and guard script are already gone from your files. Disconnecting clears
          Nakama’s record of them. No file changes.
        </p>
        <ul v-else class="dialog-files" aria-label="Files Disconnect changes">
          <li v-for="file in review.files" :key="file.path" data-test="disconnect-file">
            <div class="dialog-file">
              <span class="dialog-file-name">
                <span class="mono dialog-path">{{ file.path }}</span>
                <span class="dialog-meta">
                  {{ purposeText(file) }} ·
                  <span class="tabular" aria-hidden="true">{{
                    countsText(file.added, file.removed)
                  }}</span>
                  <span class="visually-hidden">{{ countsLabel(file.added, file.removed) }}</span>
                </span>
              </span>
              <button
                type="button"
                class="btn dialog-toggle"
                :aria-expanded="isOpen(file.path)"
                data-test="disconnect-diff-toggle"
                @click="toggle(file.path)"
              >
                {{ isOpen(file.path) ? 'Hide changes' : 'Show changes' }}
                <span class="visually-hidden">to {{ file.path }}</span>
              </button>
            </div>
            <DiffView
              v-if="isOpen(file.path)"
              :key="`${review.id}:${file.path}`"
              action="disconnect"
              :file
              :heading-level="3"
            />
          </li>
        </ul>
      </template>

      <div class="dialog-actions">
        <!-- aria-disabled, not disabled, while confirming: focus stays on the button. -->
        <button
          ref="keep"
          type="button"
          class="btn"
          data-test="cancel"
          :aria-disabled="confirming"
          @click="leave"
        >
          {{ review && reviewScope(review) === 'nothing' ? 'Close' : 'Cancel' }}
        </button>
        <button
          v-if="!review || reviewScope(review) !== 'nothing'"
          type="button"
          class="btn btn-primary"
          data-test="disconnect"
          :disabled="!review || loading"
          :aria-disabled="confirming"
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
  width: min(760px, 100%);
  max-height: calc(100vh - 32px);
  padding: 20px;
  overflow: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

.dialog-text {
  color: var(--color-muted);
  font-size: var(--text-sm);
}

.dialog-live:empty {
  display: none;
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
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.dialog-files li {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.dialog-file {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 8px 8px 12px;
  border-radius: var(--radius-sm);
  background: var(--color-surface-2);
}

.dialog-file-name {
  display: flex;
  flex-direction: column;
  min-width: 0;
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

.dialog-toggle {
  min-height: 30px;
  font-size: var(--text-xs);
}

/* Q31: drawn 30 px tall to fit the file row, with a 44 px hit area. Like `.btn::before`, it sits
   on the padding box, inside the 1 px border, and reaches past it above and below: 28 + 2 * 8 =
   44. That stays inside the file row's 8 px padding, so it never reaches the next file. */
.dialog-toggle::before {
  inset: -8px 0;
}

.dialog-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 4px;
}
</style>
