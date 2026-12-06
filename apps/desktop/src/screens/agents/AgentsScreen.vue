<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import PanelToggle from '@nakama/ui/buttons/PanelToggle.vue';
import { computed, shallowRef, useId, useTemplateRef } from 'vue';

import AgentsList from './AgentsList.vue';
import ConversationHeader from './ConversationHeader.vue';
import ConversationView from './ConversationView.vue';
import { type ConversationPlan, headerMode } from './details';
import DetailsRail from './DetailsRail.vue';
import { agentRow, CONVERSATION, type RoutedSession } from './list';
import {
  LIST_SHORTCUT,
  listToggleLabel,
  railToggleLabel,
  useAgentsLayout,
} from './useAgentsLayout';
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
const conversationPlan = shallowRef<ConversationPlan | null>(null);

// CNV-7: the conversation first. The list hides beside it, the rail opens beside or over it.
const frame = useTemplateRef<HTMLElement>('frame');
const { narrow, listShown, railShown, overlay, toggleList, toggleRail } = useAgentsLayout({
  frame,
  open: () => header.value !== null,
});
const listId = useId();
const railId = useId();
/** Where the rail is, for tests and stories: beside the conversation, over it, or closed. */
const railPlace = computed(() => {
  if (!header.value) return undefined;
  if (!railShown.value) return 'closed';
  return narrow.value ? 'over' : 'beside';
});
</script>

<template>
  <!-- PRD 08 and CNV-7: the session list, then the open session's header across the conversation
       and its details rail. The conversation runs the full height; the rail is a column beside it on
       a wide main area and a panel over it on a narrow one, never under it. Both routes of the
       screen render this one component, so the chip in effect stays while rows are picked. -->
  <!-- Escape anywhere in the window closes the rail while it lies over the conversation
       (useAgentsLayout). -->
  <div ref="frame" class="agents-frame" data-test="agents-screen">
    <div
      class="agents"
      :class="{ 'agents--open': header, 'agents--no-list': !listShown }"
      :data-rail="railPlace"
    >
      <div
        v-show="listShown"
        :id="listId"
        class="agents-side"
        data-agents-part="list"
        data-test="agents-side"
      >
        <AgentsList :list />
      </div>
      <div class="agents-main">
        <ConversationHeader v-if="header" :row="header" :mode :error="markError" @mark="markRead">
          <template #start>
            <PanelToggle
              icon="sidebar"
              :label="listToggleLabel(listShown)"
              :shown="listShown"
              :controls="listShown ? listId : null"
              :keyshortcuts="LIST_SHORTCUT.aria"
              data-agents-part="list-toggle"
              data-test="list-toggle"
              @toggle="toggleList"
            />
          </template>
          <template #end>
            <PanelToggle
              icon="details"
              :label="railToggleLabel(railShown)"
              :shown="railShown"
              :controls="railShown ? railId : null"
              data-agents-part="rail-toggle"
              data-test="rail-toggle"
              @toggle="toggleRail"
            />
          </template>
        </ConversationHeader>
        <div class="agents-body">
          <!-- Inert under the rail lying over it: Tab and the pointer never reach what it covers. -->
          <section
            class="agents-conversation"
            :class="{ 'agents-conversation--open': selected }"
            aria-labelledby="conversation-heading"
            :inert="overlay || undefined"
            data-test="agents-conversation"
          >
            <h2 v-if="!header" id="conversation-heading" class="visually-hidden">Conversation</h2>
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
          <!-- Focusable from code only: opened over the conversation, focus moves into it. -->
          <div
            v-if="selected && header && railShown"
            :id="railId"
            class="agents-rail"
            :class="{ 'agents-rail--over': narrow }"
            tabindex="-1"
            data-agents-part="rail"
          >
            <DetailsRail :session="selected" :row="header" :plan="pane ? null : conversationPlan" />
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
/*
 * CNV-7: the list (264 px, down to 240), and the main area: the header across it, then the
 * conversation and the rail (300 px) side by side, each scrolling apart. On a narrow main area the
 * rail lies over the conversation's end, under the header. In a very narrow one everything stacks,
 * the list first.
 */
.agents-frame {
  height: 100%;
  container-type: inline-size;
}

.agents {
  display: grid;
  grid-template-columns: minmax(240px, 264px) minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr);
  height: 100%;
}

.agents--no-list {
  grid-template-columns: minmax(0, 1fr);
}

.agents-side {
  overflow: auto;
  border-inline-end: 1px solid var(--color-border);
  overscroll-behavior: contain;
}

.agents-main {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
}

.agents-body {
  position: relative;
  display: flex;
  flex: 1;
  min-height: 0;
}

.agents-conversation {
  display: flex;
  flex: 1;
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

/* The conversation's feed scrolls itself, from edge to edge: its column centres inside it. */
.agents-conversation--open {
  overflow: hidden;
  padding: 0 0 16px;
}

.agents-rail {
  flex: none;
  width: 300px;
  overflow: auto;
  border-inline-start: 1px solid var(--color-border);
  overscroll-behavior: contain;
}

.agents-rail:focus {
  outline: none;
}

/* Focus moved into the rail as it opens over the conversation: a ring when the keyboard moved it. */
.agents-rail:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: -2px;
}

/* Over the conversation: a panel at its end, under the header, that leaves some of it in sight. */
.agents-rail--over {
  position: absolute;
  inset-block: 0;
  inset-inline-end: 0;
  z-index: 1;
  width: min(300px, calc(100% - 48px));
  background: var(--color-surface);
  box-shadow: var(--shadow-overlay);
}

@container (max-width: 620px) {
  .agents {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto;
    height: auto;
  }

  .agents-side,
  .agents-conversation {
    max-height: none;
    overflow: visible;
  }

  .agents-side {
    border-inline-end: 0;
    border-block-end: 1px solid var(--color-border);
  }

  /* Stacked, the page scrolls: the conversation gets a height of its own. */
  .agents--open .agents-main {
    height: min(80vh, 760px);
  }

  .agents-conversation--open {
    overflow: hidden;
  }
}
</style>
