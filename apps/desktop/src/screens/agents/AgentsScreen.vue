<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import { computed } from 'vue';

import { sessionTitle } from '../home/projects';
import AgentsList from './AgentsList.vue';
import { CONVERSATION, type RoutedSession } from './list';
import { useAgentsList } from './useAgentsList';

const props = defineProps<{
  /** The session the route selects (`#/agents/<source>/<id>`); none on `#/agents`. */
  session?: RoutedSession | null | undefined;
}>();

const list = useAgentsList(() => props.session);
const { session: selected, loading } = list;

/** What the conversation area says until the conversation view is built (CNV-3). */
const pane = computed(() => {
  if (!props.session) return CONVERSATION.pick;
  if (selected.value) return CONVERSATION.coming;
  return loading.value ? null : CONVERSATION.missing;
});
const title = computed(() => (selected.value ? sessionTitle(selected.value) : null));
</script>

<template>
  <!-- PRD 08: the session list beside the conversation. Both routes of the screen render this one
       component, so the chip in effect stays while rows are picked. The details rail joins with
       CNV-4. -->
  <div class="agents-frame" data-test="agents-screen">
    <div class="agents">
      <AgentsList class="agents-side" :list />
      <section class="agents-conversation" aria-labelledby="conversation-heading">
        <h2
          id="conversation-heading"
          :class="{ 'visually-hidden': !title }"
          data-test="conversation-title"
        >
          {{ title ?? 'Conversation' }}
        </h2>
        <EmptyState
          v-if="pane"
          class="agents-pane"
          :title="pane.title"
          :hint="pane.hint"
          tone="plain"
          data-test="conversation-pane"
        />
      </section>
    </div>
  </div>
</template>

<style scoped>
/*
 * Two panes that scroll apart, each in its own column: the list (280 to 340 px, as on the board)
 * and the conversation. In a narrow main area they stack, the list first.
 */
.agents-frame {
  height: 100%;
  container-type: inline-size;
}

.agents {
  display: grid;
  grid-template-columns: minmax(280px, 340px) minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr);
  height: 100%;
}

.agents-side {
  overflow: auto;
  border-inline-end: 1px solid var(--color-border);
  overscroll-behavior: contain;
}

.agents-conversation {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  overflow: auto;
  padding: 18px 28px;
  overscroll-behavior: contain;
}

.agents-conversation h2 {
  font-size: var(--text-lg);
}

.agents-pane {
  flex: 1;
  justify-content: center;
}

@container (max-width: 620px) {
  .agents {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto auto;
    height: auto;
  }

  .agents-side,
  .agents-conversation {
    overflow: visible;
  }

  .agents-side {
    border-inline-end: 0;
    border-block-end: 1px solid var(--color-border);
  }
}
</style>
