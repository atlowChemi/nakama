<script setup lang="ts">
import { useId, useTemplateRef, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    /** What the field is for, as its label and placeholder: "Message this session". */
    label: string;
    /** The line under the field: what a message can and cannot do. */
    helper: string;
    /** The send button's text. */
    sendLabel?: string;
    /** A message is on its way: the field and button wait. */
    busy?: boolean;
    /** The send button's text while busy. */
    busyLabel?: string;
    /** A line about the next message, such as why the last one failed. */
    note?: string | null;
    /** The newest message's state, read out as it changes ("Delivered"). */
    status?: string | null;
    /** The session cannot be messaged: the block shown instead of the field. */
    unavailable?: { title: string; reason: string } | null;
  }>(),
  {
    sendLabel: 'Send',
    busy: false,
    busyLabel: 'Sending…',
    note: null,
    status: null,
    unavailable: null,
  },
);

const draft = defineModel<string>({ required: true });

const emit = defineEmits<{
  /** Send the draft. */
  send: [];
}>();

const helperId = useId();
const noteId = useId();

const root = useTemplateRef<HTMLElement>('root');
const block = useTemplateRef<HTMLElement>('block');

// When the block replaces the form while focus is in it, focus would fall to the page: move it
// to the block, which says why. Whether focus was in the form is read before the update.
let focusWasInForm = false;
watch(
  () => props.unavailable !== null,
  () => {
    focusWasInForm = root.value?.contains(document.activeElement) ?? false;
  },
  { flush: 'pre' },
);
watch(
  () => props.unavailable !== null,
  (now) => {
    if (now && focusWasInForm) block.value?.focus();
    focusWasInForm = false;
  },
  { flush: 'post' },
);

/**
 * Enter sends, Shift+Enter starts a new line. Nothing while composing text in an input method:
 * WebKit ends the composition before the confirming Enter's keydown, which then carries key code
 * 229 instead of `isComposing`.
 */
function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing || event.keyCode === 229) {
    return;
  }
  event.preventDefault();
  if (!props.busy && draft.value.trim() !== '') emit('send');
}

function onSubmit(): void {
  if (!props.busy && draft.value.trim() !== '') emit('send');
}
</script>

<template>
  <!-- The conversation's composer (PRD 09 FR-11, FR-13): a field and a send button, with a line
       on what a message can do. When the session cannot be messaged, a block says why instead.
       The newest message's state is read out from a live region. -->
  <div ref="root" class="composer">
    <div
      v-if="unavailable"
      ref="block"
      class="composer-unavailable"
      role="status"
      tabindex="-1"
      data-test="composer-unavailable"
    >
      <p class="composer-unavailable-title">{{ unavailable.title }}</p>
      <p class="composer-unavailable-reason">{{ unavailable.reason }}</p>
    </div>
    <form v-else class="composer-form" data-test="composer" @submit.prevent="onSubmit">
      <textarea
        v-model="draft"
        class="composer-field"
        rows="2"
        :aria-label="label"
        :placeholder="label"
        :aria-describedby="note ? `${noteId} ${helperId}` : helperId"
        :readonly="busy"
        data-test="composer-field"
        @keydown="onKeydown"
      />
      <div class="composer-foot">
        <p :id="helperId" class="composer-helper" data-test="composer-helper">{{ helper }}</p>
        <button
          type="submit"
          class="btn btn-sm btn-primary composer-send"
          :aria-disabled="busy || draft.trim() === '' ? 'true' : undefined"
          data-test="composer-send"
        >
          {{ busy ? busyLabel : sendLabel }}
        </button>
      </div>
      <!-- Always there, so a new note is read out; hidden while empty. -->
      <p
        :id="noteId"
        :class="note ? 'composer-note' : 'visually-hidden'"
        role="status"
        data-test="composer-note"
      >
        {{ note }}
      </p>
    </form>
    <p class="visually-hidden" role="status" aria-live="polite" data-test="composer-status">
      {{ status ?? '' }}
    </p>
  </div>
</template>

<style scoped>
.composer {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.composer-form {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
}

.composer-field {
  width: 100%;
  min-height: 44px;
  max-height: 160px;
  padding: 6px 8px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-text);
  font-size: var(--text-base);
  line-height: var(--leading-body);
  resize: vertical;
}

.composer-field::placeholder {
  color: var(--color-subtle);
}

.composer-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.composer-helper,
.composer-note {
  margin: 0;
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.composer-note {
  color: var(--color-text);
}

.composer-send {
  flex: none;
}

.composer-unavailable {
  padding: 10px 14px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--color-surface);
  font-size: var(--text-sm);
}

.composer-unavailable-title {
  margin: 0;
  font-weight: var(--weight-semibold);
}

.composer-unavailable-reason {
  margin: 2px 0 0;
  color: var(--color-muted);
}
</style>
