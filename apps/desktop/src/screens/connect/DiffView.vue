<script setup lang="ts">
import { useId } from 'vue';

import type { ReviewAction, ReviewFile } from '../../bindings';
import { backupText, countsLabel, countsText, plural } from './review';
import { useUnfold } from './selection';

const props = withDefaults(
  defineProps<{
    action: ReviewAction;
    file: ReviewFile;
    /** The level of the heading naming the file: 2 on the review screen, 3 inside a dialog. */
    headingLevel?: 2 | 3;
  }>(),
  { headingLevel: 2 },
);

// Several diffs can show at once (the Disconnect dialog): each heading needs its own id.
const headingId = useId();

const { items, toggle } = useUnfold(
  () => props.action,
  () => props.file,
);
</script>

<template>
  <section class="diff" :aria-labelledby="headingId">
    <header class="diff-header">
      <component
        :is="`h${headingLevel}`"
        :id="headingId"
        class="diff-path mono"
        data-test="diff-path"
      >
        {{ file.path }}
      </component>
      <p class="diff-backup" data-test="diff-backup">{{ backupText(file) }}</p>
    </header>
    <!-- Long lines scroll sideways: focusable, so the keyboard can scroll it too (axe
         scrollable-region-focusable, found in WebKit inside the shell). -->
    <div class="diff-scroll" tabindex="0" role="group" :aria-labelledby="headingId">
      <table class="diff-table" data-test="diff-table">
        <caption class="visually-hidden">
          Changes to
          {{ file.path
          }}:
          {{ countsLabel(file.added, file.removed)
          }}. Unchanged lines far from a change are folded.
        </caption>
        <thead class="visually-hidden">
          <tr>
            <th scope="col">Line before</th>
            <th scope="col">Line after</th>
            <th scope="col">Change</th>
            <th scope="col">Text</th>
          </tr>
        </thead>
        <tbody>
          <template v-for="item in items" :key="item.key">
            <tr v-if="item.type === 'note'" class="diff-note-row" data-test="diff-note">
              <td colspan="4" class="diff-note">{{ item.text }}</td>
            </tr>
            <tr v-if="item.type === 'folded'" class="diff-fold-row" data-test="diff-fold">
              <td colspan="4">
                <button
                  type="button"
                  class="diff-fold"
                  :aria-expanded="item.open"
                  @click="toggle(item.index)"
                >
                  {{ item.open ? 'Hide' : '' }}
                  {{ plural(item.count, 'unchanged line') }}
                </button>
              </td>
            </tr>
            <tr
              v-if="item.type === 'line'"
              :class="['diff-line', `diff-line--${item.line.kind}`]"
              :data-test="`diff-line-${item.line.kind}`"
            >
              <td class="diff-num tabular">{{ item.line.old_line ?? '' }}</td>
              <td class="diff-num tabular">{{ item.line.new_line ?? '' }}</td>
              <td class="diff-mark">
                <template v-if="item.line.kind === 'added'">
                  <span aria-hidden="true">+</span><span class="visually-hidden">Added</span>
                </template>
                <template v-else-if="item.line.kind === 'removed'">
                  <span aria-hidden="true">−</span><span class="visually-hidden">Removed</span>
                </template>
              </td>
              <td class="diff-text mono">{{ item.line.text }}</td>
            </tr>
          </template>
        </tbody>
      </table>
    </div>
    <p class="diff-counts tabular" aria-hidden="true">{{ countsText(file.added, file.removed) }}</p>
  </section>
</template>

<style scoped>
.diff {
  display: flex;
  flex-direction: column;
  min-width: 0;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
  overflow: hidden;
}

.diff-header {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 12px 16px;
  border-bottom: 1px solid var(--color-border);
}

.diff-path {
  font-size: var(--text-sm);
  font-weight: var(--weight-semibold);
  overflow-wrap: anywhere;
}

.diff-backup {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.diff-scroll {
  overflow: auto;
}

.diff-table {
  width: 100%;
  border-collapse: collapse;
  font-size: var(--text-code);
  line-height: var(--leading-code);
}

.diff-num {
  width: 1%;
  padding: 0 8px;
  color: var(--color-subtle);
  font-family: var(--font-mono);
  text-align: right;
  white-space: nowrap;
  user-select: none;
}

.diff-mark {
  width: 1%;
  padding: 0 4px;
  font-family: var(--font-mono);
  text-align: center;
  user-select: none;
}

.diff-text {
  padding: 0 16px 0 4px;
  white-space: pre;
}

/*
 * Added and removed lines differ by their mark, a left rule and a hidden "Added"/"Removed", not by
 * color alone (FR-16). Amber means "needs you" everywhere else, so removed lines stay gray.
 */
.diff-line--added {
  background: var(--color-blue-bg);
}

.diff-line--added .diff-mark,
.diff-line--added .diff-num {
  color: var(--color-blue);
}

.diff-line--added td:first-child {
  box-shadow: inset 3px 0 0 var(--color-blue);
}

.diff-line--removed {
  background: var(--color-idle-bg);
}

.diff-line--removed .diff-mark,
.diff-line--removed .diff-num,
.diff-line--removed .diff-text {
  color: var(--color-muted);
}

.diff-line--removed td:first-child {
  box-shadow: inset 3px 0 0 var(--color-muted);
}

.diff-note {
  padding: 8px 16px;
  border-top: 1px solid var(--color-border);
  border-bottom: 1px solid var(--color-border);
  background: var(--color-code-bg);
  color: var(--color-muted);
  font-family: var(--font-sans);
  font-size: var(--text-xs);
  line-height: var(--leading-body);
}

.diff-fold-row td {
  padding: 0;
  background: var(--color-code-bg);
}

.diff-fold {
  position: relative;
  width: 100%;
  padding: 4px 16px;
  border: 0;
  border-block: 1px solid var(--color-border);
  background: transparent;
  color: var(--color-muted);
  font-size: var(--text-xs);
  text-align: left;
}

/* Q31: the fold keeps its drawn height (one line of small text), with a 44 px hit area: a
   transparent box centered on it, reaching over the edges of the lines above and below. Those
   are text, not controls, so nothing else loses a click. */
.diff-fold::before {
  content: '';
  position: absolute;
  inset: 50% 0 auto;
  height: 44px;
  translate: 0 -50%;
}

/* The scroll box clips what reaches past the table, so a fold on the first or last row reaches
   over the lines on its inner side only. */
.diff-fold-row:first-child .diff-fold::before {
  top: 0;
  translate: none;
}

.diff-fold-row:last-child .diff-fold::before {
  top: auto;
  bottom: 0;
  translate: none;
}

.diff-fold:hover {
  color: var(--color-text);
}

.diff-counts {
  padding: 8px 16px;
  border-top: 1px solid var(--color-border);
  color: var(--color-muted);
  font-size: var(--text-xs);
}
</style>
