<script setup lang="ts">
import { computed, useId, useTemplateRef } from 'vue';

import { useOverflow } from '../blocks/useOverflow';
import { CodeTokens } from '../markdown/CodeLines';
import { JSON_LANG, jsonHighlightable, jsonText } from '../markdown/json';
import { useHighlight } from '../markdown/useHighlight';
import type { ToolCallState } from './conversation';
import Disclosure from './Disclosure.vue';

const props = withDefaults(
  defineProps<{
    /** The tool, as people read it: `Bash`, `Edit`, `WebFetch`. */
    name: string;
    /** What it acts on, in one line: the command, the path or the pattern. */
    detail?: string | null;
    /**
     * The detail's language when it is code (`bash` for a command), to highlight it; null keeps it
     * plain. The output is highlighted only when it is a whole JSON object or array.
     */
    lang?: string | null;
    /**
     * What the call was given, as pretty-printed JSON, shown above the output when expanded and
     * highlighted as JSON unless it is larger than `MAX_JSON_CHARS`. Null shows none: a command,
     * whose detail says it all.
     */
    input?: string | null;
    /** Some strings in the input were cut short: it is still whole JSON, but not all of it. */
    inputTruncated?: boolean;
    /** Where it stands. */
    state: ToolCallState;
    /** How long it took, already in words ("1.2 s"). */
    duration?: string | null;
    /**
     * Who let it run or stopped it, in words ("Denied from Nakama"), when that is worth saying. It
     * shows on the collapsed line after the state.
     */
    decision?: string | null;
    /**
     * The decision denied the call. On a denied call it then says so itself, and takes the place of
     * "Denied"; a call denied after it was allowed still says "Denied".
     */
    decisionDenies?: boolean;
    /** What it returned. */
    output?: string | null;
    /** The output was cut short. */
    truncated?: boolean;
    /** Whether the output shows. */
    expanded: boolean;
  }>(),
  {
    detail: null,
    lang: null,
    input: null,
    inputTruncated: false,
    duration: null,
    decision: null,
    decisionDenies: false,
    output: null,
    truncated: false,
  },
);

const emit = defineEmits<{ 'update:expanded': [expanded: boolean] }>();

const STATE_LABEL: Record<ToolCallState, string | null> = {
  running: 'Running',
  succeeded: null,
  failed: 'Failed',
  denied: 'Denied',
};
/** The state in words. A decision that denied the call says so, and by whom, in its place. */
const stateLabel = computed(() =>
  props.state === 'denied' && props.decision && props.decisionDenies
    ? null
    : STATE_LABEL[props.state],
);

/** The detail's tokens, once highlighted: lazily, a row at a time, so a long feed never waits. */
const lines = useHighlight(
  () => props.detail ?? '',
  () => (props.detail ? props.lang : null),
  () => true,
);

/** The input's tokens, highlighted as JSON once the row is expanded, if small enough. */
const inputLines = useHighlight(
  () => (props.expanded ? (props.input ?? '') : ''),
  () => (props.expanded && props.input && jsonHighlightable(props.input) ? JSON_LANG : null),
  () => true,
);

/**
 * The output pretty-printed, when it is a whole JSON object or array; parsed only once the row is
 * expanded. Output cut short is never JSON: it stays as it came.
 */
const outputJson = computed(() =>
  props.expanded && props.output && !props.truncated ? jsonText(props.output) : null,
);
const outputLines = useHighlight(
  () => outputJson.value ?? '',
  () => (outputJson.value ? JSON_LANG : null),
  () => true,
);

/** The labels the input and output blocks are named by. */
const inputLabel = useId();
const outputLabel = useId();

const detailLine = useTemplateRef<HTMLElement>('detailLine');
/** The one-line detail is cut short: the whole of it shows when expanded. */
const detailCut = useOverflow(detailLine, 'inline');
const empty = computed(() => (props.state === 'running' ? 'No output yet.' : 'No output.'));
</script>

<template>
  <!-- A tool call on one line (tool, what it acts on, duration) that expands to its output
       (PRD 08 FR-5). Its state is said in words, not only by colour. -->
  <Disclosure
    class="tool-call"
    :class="`tool-call--${state}`"
    :expanded
    data-test="tool-call"
    @update:expanded="emit('update:expanded', $event)"
  >
    <template #summary>
      <span class="tool-call-name">{{ name }}</span>
      <!-- Keyed by its text: a new detail is a new element, measured again. -->
      <span
        v-if="detail"
        ref="detailLine"
        :key="detail"
        class="tool-call-detail mono"
        :data-highlighted="lines ? 'true' : undefined"
        ><CodeTokens :code="detail" :lines
      /></span>
      <span v-if="stateLabel" class="tool-call-state">{{ stateLabel }}</span>
      <span v-if="decision" class="tool-call-decision">{{ decision }}</span>
      <span v-if="duration" class="tool-call-duration">{{ duration }}</span>
    </template>
    <p
      v-if="detail && detailCut && !input"
      class="tool-call-full mono"
      :data-highlighted="lines ? 'true' : undefined"
    >
      <CodeTokens :code="detail" :lines />
    </p>
    <template v-if="input">
      <p :id="inputLabel" class="tool-call-label">Input</p>
      <pre
        class="tool-call-output mono"
        tabindex="0"
        :aria-labelledby="inputLabel"
        data-test="tool-call-input"
        :data-highlighted="inputLines ? 'true' : undefined"
      ><code><CodeTokens :code="input" :lines="inputLines" /></code></pre>
      <p v-if="inputTruncated" class="tool-call-cut">Long values in the input are cut short.</p>
      <p :id="outputLabel" class="tool-call-label">Output</p>
    </template>
    <pre
      v-if="output"
      class="tool-call-output mono"
      tabindex="0"
      :aria-labelledby="input ? outputLabel : undefined"
      :aria-label="input ? undefined : 'Output'"
      data-test="tool-call-output"
      :data-json="outputJson ? 'true' : undefined"
      :data-highlighted="outputLines ? 'true' : undefined"
    ><code><CodeTokens :code="outputJson ?? output" :lines="outputLines" /></code></pre>
    <p v-else class="tool-call-empty">{{ empty }}</p>
    <p v-if="truncated" class="tool-call-cut">The output is cut short here.</p>
  </Disclosure>
</template>

<style scoped>
.tool-call-name {
  flex: none;
  font-weight: var(--weight-semibold);
}

.tool-call-detail {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  /* Plain tokens of a highlighted command keep the line's quiet colour; the others are coloured
     with the code tokens, which meet 4.5:1 on the row's surfaces too (tests/tokens.test.ts). */
  --shiki-foreground: var(--color-muted);

  color: var(--color-muted);
  font-size: var(--text-code);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tool-call-state,
.tool-call-decision,
.tool-call-duration {
  flex: none;
  margin-inline-start: auto;
  color: var(--color-muted);
  font-size: var(--text-xs);
  font-variant-numeric: tabular-nums;
}

/* Only the first item after the detail is pushed to the end; the rest follow it. */
.tool-call-detail + .tool-call-state,
.tool-call-detail + .tool-call-decision,
.tool-call-detail + .tool-call-duration,
.tool-call-state + .tool-call-decision,
.tool-call-state + .tool-call-duration,
.tool-call-decision + .tool-call-duration {
  margin-inline-start: 0;
}

.tool-call--running .tool-call-state {
  color: var(--color-blue);
}

.tool-call--failed .tool-call-state,
.tool-call--denied .tool-call-state,
.tool-call--denied .tool-call-decision {
  color: var(--color-amber);
}

.tool-call-empty,
.tool-call-cut {
  margin: 0 0 8px;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.tool-call-cut {
  margin: 8px 0 0;
}

.tool-call-label {
  margin: 0 0 4px;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.tool-call-label + .tool-call-output + .tool-call-label,
.tool-call-label + .tool-call-output + .tool-call-cut + .tool-call-label {
  margin-block-start: 8px;
}

.tool-call-full {
  margin: 0 0 8px;
  font-size: var(--text-code);
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.tool-call-output {
  max-height: calc(20lh + 16px);
  margin: 0;
  padding: 8px 10px;
  overflow: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xs);
  background: var(--color-code-bg);
  color: var(--shiki-foreground, var(--color-text));
  font-size: var(--text-code);
  line-height: var(--leading-code);
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.tool-call-output:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 1px;
}
</style>
