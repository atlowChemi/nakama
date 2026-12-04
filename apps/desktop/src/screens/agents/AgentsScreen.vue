<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import { computed, shallowRef } from 'vue';

import type { Plan } from '../../bindings';
import AgentsList from './AgentsList.vue';
import ConversationHeader from './ConversationHeader.vue';
import ConversationView from './ConversationView.vue';
import { headerMode } from './details';
import DetailsRail from './DetailsRail.vue';
import { agentRow, CONVERSATION, type RoutedSession } from './list';
import { useAgentsList } from './useAgentsList';
import { useMarkSeen } from './useMarkSeen';

const props = defineProps<{
  /** The session the route selects (`#/agents/<source>/<id>`); none on `#/agents`. */
  session?: RoutedSession | null | undefined;
}>();

const list = useAgentsList(() => props.session);
const { session: selected, loading } = list;

/** What the conversation area says when no conversation shows. */
const pane = computed(() => {
  if (!props.session) return CONVERSATION.pick;
  if (selected.value) return null;
  return loading.value ? null : CONVERSATION.missing;
});
/** The open session's header, as its row names it. */
const header = computed(() => (selected.value ? agentRow(selected.value) : null));
const mode = computed(() => (selected.value ? headerMode(selected.value) : null));
// Opening a conversation marks it seen; Mark as read covers a reply read elsewhere (FR-2a).
const { error: markError, markRead } = useMarkSeen(selected);
/** The open conversation's plan, as its transcript leaves it (null until read, or none). */
const conversationPlan = shallowRef<Plan | null>(null);
</script>

<template>
  <!-- PRD 08: the session list, the conversation, and the open session's details rail. Both routes
       of the screen render this one component, so the chip in effect stays while rows are picked.
       The open session's header heads the conversation. -->
  <div class="agents-frame" data-test="agents-screen">
    <div class="agents" :class="{ 'agents--rail': selected && header }">
      <AgentsList class="agents-side" :list />
      <section
        class="agents-conversation"
        :class="{ 'agents-conversation--open': selected }"
        aria-labelledby="conversation-heading"
      >
        <ConversationHeader v-if="header" :row="header" :mode :error="markError" @mark="markRead" />
        <h2 v-else id="conversation-heading" class="visually-hidden">Conversation</h2>
        <EmptyState
          v-if="pane"
          class="agents-pane"
          :title="pane.title"
          :hint="pane.hint"
          tone="plain"
          data-test="conversation-pane"
        />
        <ConversationView
          v-else-if="selected"
          :session="selected"
          @plan="(plan) => (conversationPlan = plan)"
        />
      </section>
      <DetailsRail
        v-if="selected && header"
        class="agents-rail"
        :session="selected"
        :row="header"
        :plan="pane ? null : conversationPlan"
      />
    </div>
  </div>
</template>

<style scoped>
/*
 * Panes that scroll apart, each in its own column: the list (280 to 340 px, as on the board), the
 * conversation, and the open session's details rail (240 to 300 px). In a middle-sized main area
 * the rail sits under the conversation; in a narrow one everything stacks, the list first.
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

/* The conversation's feed scrolls itself, under the header. */
.agents-conversation--open {
  overflow: hidden;
}

.agents--rail {
  grid-template-columns: minmax(280px, 340px) minmax(0, 1fr) minmax(240px, 300px);
}

.agents-rail {
  overflow: auto;
  border-inline-start: 1px solid var(--color-border);
  overscroll-behavior: contain;
}

@container (max-width: 1080px) {
  /* The rail under the conversation takes what the conversation leaves, and scrolls. */
  .agents--rail {
    grid-template-columns: minmax(280px, 340px) minmax(0, 1fr);
    grid-template-rows: minmax(min(480px, 100%), 1fr) minmax(0, auto);
  }

  .agents--rail .agents-side {
    grid-row: 1 / span 2;
  }

  .agents-rail {
    max-height: 45vh;
    border-block-start: 1px solid var(--color-border);
    border-inline-start: 0;
  }
}

@container (max-width: 620px) {
  .agents,
  .agents--rail {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto;
    height: auto;
  }

  .agents--rail .agents-side {
    grid-row: auto;
  }

  .agents-side,
  .agents-conversation,
  .agents-rail {
    max-height: none;
    overflow: visible;
  }

  .agents-side {
    border-inline-end: 0;
    border-block-end: 1px solid var(--color-border);
  }

  /* Stacked, the page scrolls: the feed gets a height of its own. */
  .agents-conversation--open {
    height: min(80vh, 760px);
    overflow: hidden;
  }
}
</style>
