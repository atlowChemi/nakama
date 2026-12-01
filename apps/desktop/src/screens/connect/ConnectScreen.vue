<script setup lang="ts">
import { onMounted, useTemplateRef } from 'vue';

import type { ConnectionStatus } from '../../bindings';
import DevBuildWarning from './DevBuildWarning.vue';
import DiffView from './DiffView.vue';
import FileList from './FileList.vue';
import {
  BLOCKED_HINT,
  BLOCKED_TITLE,
  countsLabel,
  findingText,
  GUARANTEES,
  TEMPORARY_HINT,
  TEMPORARY_TITLE,
  totalText,
} from './review';
import { useFileSelection } from './selection';
import { reviewScope, useReview } from './useReview';

const emit = defineEmits<{
  /** The user left without connecting. */
  cancel: [];
  /** Connect wrote the files. */
  connected: [status: ConnectionStatus];
  /** A confirm started (true) or settled (false); the screen cannot close meanwhile. */
  busy: [confirming: boolean];
}>();

const { review, loading, confirming, error, changed, retry, submit, cancel } = useReview(
  'connect',
  {
    onApplied: (status) => emit('connected', status),
    onConfirming: (busy) => emit('busy', busy),
  },
);
const { selected, file, select } = useFileSelection(review);

const heading = useTemplateRef<HTMLElement>('heading');
onMounted(() => heading.value?.focus());

/** Leaves without connecting; does nothing while a confirm runs, so its outcome is shown. */
function leave(): void {
  if (cancel()) emit('cancel');
}
</script>

<template>
  <div class="connect" @keydown.esc="leave">
    <header class="connect-header">
      <div class="connect-title">
        <h1 ref="heading" tabindex="-1">Connect {{ review?.integration ?? 'Claude Code' }}</h1>
        <p class="connect-sub">Nothing is written until you confirm.</p>
      </div>
      <p
        v-if="review && reviewScope(review) === 'files'"
        class="connect-total tabular"
        data-test="total"
      >
        <span aria-hidden="true">{{ totalText(review) }}</span>
        <span class="visually-hidden">
          {{ review.files.length }} {{ review.files.length === 1 ? 'file' : 'files' }},
          {{ countsLabel(review.added, review.removed) }}
        </span>
      </p>
    </header>

    <!-- Always present, so screen readers hear what appears in it. -->
    <div role="status" class="connect-live" data-test="live">
      <p v-if="loading" class="connect-status">Reading your Claude Code settings…</p>
      <p v-else-if="confirming" class="visually-hidden">Connecting…</p>
      <p v-if="changed" class="connect-notice" data-test="changed">
        A file changed since this preview, so nothing was written. These are the changes as the
        files are now.
      </p>
    </div>

    <div v-if="error" class="connect-error" role="alert" data-test="error">
      <p v-if="error.kind === 'hooks_blocked'" class="connect-error-title" data-test="blocked">
        {{ BLOCKED_TITLE }}
      </p>
      <p>{{ error.message }}</p>
      <p v-if="error.kind === 'hooks_blocked'">{{ BLOCKED_HINT }}</p>
      <p
        v-if="error.kind === 'temporary_location'"
        class="connect-error-title"
        data-test="temporary"
      >
        {{ TEMPORARY_TITLE }}
      </p>
      <p v-if="error.kind === 'temporary_location'">{{ TEMPORARY_HINT }}</p>
      <button
        v-if="error.kind !== 'unavailable' && error.kind !== 'temporary_location'"
        type="button"
        class="btn"
        @click="retry"
      >
        {{ error.kind === 'hooks_blocked' ? 'Check again' : 'Try again' }}
      </button>
    </div>

    <template v-if="review && !loading">
      <DevBuildWarning v-if="review.dev_warning" action="connect" :warning="review.dev_warning" />
      <p v-if="review.probe_hooks" class="connect-notice" data-test="probe-hooks">
        <!-- One flex item, so the inline code stays in the sentence. -->
        <span>
          Development build: <code>{{ review.probe_hooks.variable }}=1</code> is set, so this
          Connect also adds hooks for a probe capture: {{ review.probe_hooks.events.join(', ') }}.
          To remove them, start Nakama without it, then Disconnect and Connect again.
        </span>
      </p>
      <!-- Which Claude Code the hooks are for: the oldest that reads the settings (INS-8). -->
      <p class="connect-notice" data-test="planned-for">
        <template v-if="review.planned_for">
          For Claude Code {{ review.planned_for.version }} ({{ review.planned_for.source }}), the
          oldest that reads these settings.
        </template>
        <template v-else>
          Claude Code’s version could not be read, so Connect adds only the hooks every version
          Nakama supports has.
        </template>
      </p>
      <p v-if="!review.installed" class="connect-notice" data-test="not-installed">
        Claude Code’s settings folder was not found on this Mac. Connecting creates it, and sessions
        report once Claude Code runs.
      </p>
      <ul v-if="review.findings.length > 0" class="connect-findings" data-test="findings">
        <li v-for="finding in review.findings" :key="`${finding.type}:${finding.entry}`">
          {{ findingText(finding) }}
        </li>
      </ul>

      <p v-if="reviewScope(review) === 'nothing'" class="connect-notice" data-test="nothing">
        Claude Code is already connected. There is nothing to change.
      </p>
      <p v-else-if="reviewScope(review) === 'markers'" class="connect-notice" data-test="markers">
        Nakama’s hooks are already in your Claude Code settings, but Nakama has no record of them.
        Connecting records them, so Disconnect can remove them later. No file changes.
      </p>
      <div v-else class="connect-body">
        <FileList :files="review.files" :selected @select="select" />
        <DiffView v-if="file" :key="`${review.id}:${file.path}`" action="connect" :file />
      </div>
    </template>

    <footer class="connect-footer">
      <ul class="connect-guarantees" aria-label="Guarantees">
        <li v-for="guarantee in GUARANTEES" :key="guarantee">{{ guarantee }}</li>
      </ul>
      <div class="connect-actions">
        <!-- aria-disabled, not disabled, while confirming: focus stays on the button. -->
        <button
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
          data-test="connect"
          :disabled="!review || loading"
          :aria-disabled="confirming"
          @click="submit"
        >
          {{ confirming ? 'Connecting…' : 'Connect' }}
        </button>
      </div>
    </footer>
  </div>
</template>

<style scoped>
.connect {
  display: flex;
  flex-direction: column;
  gap: 20px;
  min-height: 100vh;
  padding: 28px 32px 0;
}

.connect-header {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 8px 24px;
}

.connect-title {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.connect-title h1:focus {
  outline: none;
}

.connect-sub,
.connect-total,
.connect-status {
  color: var(--color-muted);
}

.connect-live:empty {
  display: none;
}

.connect-total {
  font-size: var(--text-sm);
}

.connect-error,
.connect-notice,
.connect-findings {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  margin: 0;
  padding: 12px 16px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
  font-size: var(--text-sm);
}

.connect-findings {
  padding-left: 32px;
}

.connect-error-title {
  font-weight: 600;
}

.connect-body {
  display: grid;
  flex: 1;
  grid-template-columns: minmax(200px, 280px) minmax(0, 1fr);
  align-items: start;
  gap: 20px;
}

/* Narrow windows: the file list goes above the diff. */
@media (max-width: 760px) {
  .connect {
    padding: 20px 16px 0;
  }

  .connect-body {
    grid-template-columns: minmax(0, 1fr);
  }
}

.connect-footer {
  position: sticky;
  bottom: 0;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px 24px;
  margin-top: auto;
  padding: 16px 0 20px;
  border-top: 1px solid var(--color-border);
  background: var(--color-bg);
}

.connect-guarantees {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 16px;
  margin: 0;
  padding: 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
  list-style: none;
}

.connect-guarantees li::before {
  content: '✓ ';
}

.connect-actions {
  display: flex;
  gap: 8px;
  margin-left: auto;
}
</style>
