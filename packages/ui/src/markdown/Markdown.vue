<script setup lang="ts">
import { MdBlocks } from './render';
import { useMarkdown } from './useMarkdown';

const props = withDefaults(
  defineProps<{
    /** The markdown, as the agent wrote it. Untrusted: raw HTML shows as text. */
    source: string;
    /** It is still being written: parsed at most once a frame, code highlighted once complete. */
    streaming?: boolean;
  }>(),
  { streaming: false },
);

const emit = defineEmits<{
  /** A link was clicked: open `href` (an `http`, `https` or `mailto` URL) outside the app. */
  'open-link': [href: string];
}>();

const blocks = useMarkdown(
  () => props.source,
  () => props.streaming,
);

function openLink(href: string): void {
  emit('open-link', href);
}
</script>

<template>
  <!-- An agent's markdown (ADR 0003), drawn from our own node tree: no HTML string, no images
       loaded, and only http, https and mailto links, which the app opens. Other attributes
       (data-test) go to the wrapper. -->
  <div class="markdown"><MdBlocks :blocks @open-link="openLink" /></div>
</template>

<style scoped>
.markdown {
  min-width: 0;
  font-size: var(--text-base);
  line-height: var(--leading-body);
  overflow-wrap: anywhere;
}

.markdown > :deep(:first-child) {
  margin-block-start: 0;
}

.markdown > :deep(:last-child) {
  margin-block-end: 0;
}

.markdown :deep(p),
.markdown :deep(ul),
.markdown :deep(ol),
.markdown :deep(blockquote),
.markdown :deep(.md-code),
.markdown :deep(.md-table),
.markdown :deep(hr) {
  margin-block: 0 10px;
}

.markdown :deep(h1),
.markdown :deep(h2),
.markdown :deep(h3),
.markdown :deep(h4),
.markdown :deep(h5),
.markdown :deep(h6) {
  margin-block: 14px 6px;
  font-weight: var(--weight-semibold);
  line-height: 1.3;
}

.markdown :deep(h1) {
  font-size: var(--text-lg);
}

.markdown :deep(h2) {
  font-size: var(--text-md);
}

.markdown :deep(h3),
.markdown :deep(h4),
.markdown :deep(h5),
.markdown :deep(h6) {
  font-size: var(--text-base);
}

.markdown :deep(ul),
.markdown :deep(ol) {
  padding-inline-start: 22px;
}

.markdown :deep(li > ul),
.markdown :deep(li > ol),
.markdown :deep(li > p:last-child) {
  margin-block-end: 0;
}

.markdown :deep(.md-tasks) {
  padding-inline-start: 4px;
  list-style: none;
}

/* A task's state, drawn, not a control: the list is read-only. Screen readers hear "Done:". */
.markdown :deep(.md-task-box) {
  display: inline-block;
  width: 12px;
  height: 12px;
  margin-inline-end: 6px;
  border: 1.5px solid var(--color-muted);
  border-radius: 3px;
  vertical-align: -1px;
}

.markdown :deep(.md-task-box--done) {
  border-color: var(--color-text);
  background: var(--color-text);
  box-shadow: inset 0 0 0 2px var(--color-surface);
}

.markdown :deep(blockquote) {
  padding-inline-start: 12px;
  border-inline-start: 3px solid var(--color-border);
  color: var(--color-muted);
}

.markdown :deep(hr) {
  border: 0;
  border-block-start: 1px solid var(--color-border);
}

.markdown :deep(.md-code-inline) {
  padding: 1px 4px;
  border-radius: var(--radius-xs);
  background: var(--color-code-bg);
  font-size: 0.92em;
}

.markdown :deep(.md-link) {
  color: var(--color-blue);
  text-decoration: underline;
  text-underline-offset: 2px;
}

.markdown :deep(.md-link:focus-visible) {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 1px;
  border-radius: 2px;
}

.markdown :deep(.md-table) {
  max-width: 100%;
  overflow-x: auto;
}

.markdown :deep(.md-table:focus-visible) {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 1px;
}

.markdown :deep(table) {
  border-collapse: collapse;
  font-size: var(--text-sm);
}

.markdown :deep(th),
.markdown :deep(td) {
  padding: 4px 10px;
  border: 1px solid var(--color-border);
  text-align: start;
  vertical-align: top;
}

.markdown :deep(th) {
  background: var(--color-surface-2);
  font-weight: var(--weight-semibold);
}

.markdown :deep(.md-align-center) {
  text-align: center;
}

.markdown :deep(.md-align-right) {
  text-align: end;
}

.markdown :deep(.md-raw) {
  white-space: pre-wrap;
}
</style>
