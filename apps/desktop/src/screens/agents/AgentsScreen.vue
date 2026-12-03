<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import { computed } from 'vue';

import AgentsList from './AgentsList.vue';
import ConversationHeader from './ConversationHeader.vue';
import { agentRow, CONVERSATION, type RoutedSession } from './list';
import { useAgentsList } from './useAgentsList';
import { useMarkSeen } from './useMarkSeen';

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
/** The open session's header, as its row names it. */
const header = computed(() => (selected.value ? agentRow(selected.value) : null));
// Opening a conversation marks it seen; Mark as read covers a reply read elsewhere (FR-2a).
const { error: markError, markRead } = useMarkSeen(selected);
</script>

<template>
  <!-- PRD 08: the session list beside the conversation. Both routes of the screen render this one
       component, so the chip in effect stays while rows are picked. The open session's header
       heads the conversation; the details rail joins with CNV-4. -->
  <div class="agents-frame" data-test="agents-screen">
    <div class="agents">
      <AgentsList class="agents-side" :list />
      <section class="agents-conversation" aria-labelledby="conversation-heading">
        <ConversationHeader v-if="header" :row="header" :error="markError" @mark="markRead" />
        <h2 v-else id="conversation-heading" class="visually-hidden">Conversation</h2>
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
