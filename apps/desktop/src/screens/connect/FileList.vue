<script setup lang="ts">
import type { ReviewFile } from '../../bindings';
import { countsLabel, countsText, purposeText } from './review';

defineProps<{
  files: readonly ReviewFile[];
  selected: number;
}>();

const emit = defineEmits<{ select: [index: number] }>();
</script>

<template>
  <section class="files" aria-labelledby="files-heading">
    <h2 id="files-heading" class="overline files-heading">Changed files</h2>
    <ul class="files-list">
      <li v-for="(file, index) in files" :key="file.path">
        <button
          type="button"
          class="file"
          :aria-current="index === selected ? 'true' : undefined"
          data-test="file"
          @click="emit('select', index)"
        >
          <span class="file-path mono" data-test="file-path">{{ file.path }}</span>
          <span class="file-meta">
            <span data-test="file-purpose">{{ purposeText(file) }}</span>
            <span class="file-counts tabular" data-test="file-counts">
              <span aria-hidden="true">{{ countsText(file.added, file.removed) }}</span>
              <span class="visually-hidden">, {{ countsLabel(file.added, file.removed) }}</span>
            </span>
          </span>
        </button>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.files {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.files-heading {
  color: var(--color-muted);
}

.files-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.file {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  padding: 10px 12px;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  background: transparent;
  text-align: left;
}

.file:hover {
  background: var(--color-surface-2);
}

.file[aria-current='true'] {
  border-color: var(--color-border);
  background: var(--color-surface);
}

.file-path {
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  overflow-wrap: anywhere;
}

.file-meta {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.file-counts {
  white-space: nowrap;
}
</style>
