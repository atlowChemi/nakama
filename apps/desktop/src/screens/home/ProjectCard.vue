<script setup lang="ts">
import PinButton from '@nakama/ui/buttons/PinButton.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';

import type { SessionSummary } from '../../bindings';
import { sessionId } from '../../sessions/useSessions';
import { hiddenEndedText, NO_SESSIONS_ON_HOME, pinLabel, type Project } from './projects';
import SessionRow from './SessionRow.vue';

defineProps<{ project: Project }>();

const emit = defineEmits<{
  /** The user pinned or unpinned the project (PRD 07 FR-5b). */
  togglePin: [];
  /** The user asked to mark one of its sessions read (PRD 07 FR-5a). */
  markRead: [session: SessionSummary];
}>();
</script>

<template>
  <article class="project" data-test="project" :data-project-id="project.id">
    <header class="project-head">
      <div class="project-names">
        <h3 class="project-name" data-test="project-name">{{ project.name }}</h3>
        <Tooltip
          v-if="project.path"
          v-slot="tip"
          :text="project.path"
          mode="redundant"
          only-when-truncated
        >
          <span :ref="tip.trigger" class="project-path" data-test="project-path">
            {{ project.path }}
          </span>
        </Tooltip>
      </div>
      <span class="project-end">
        <span v-if="project.summary" class="project-summary" data-test="project-summary">{{
          project.summary
        }}</span>
        <!-- The no-directory group is not a project folder: it cannot be pinned. -->
        <PinButton
          v-if="project.id !== ''"
          :pinned="project.pin !== null"
          :label="pinLabel(project)"
          @toggle="emit('togglePin')"
        />
      </span>
    </header>
    <!-- A pinned project stays when none of its sessions is on Home. -->
    <p v-if="project.rows.length === 0" class="project-none" data-test="project-none">
      {{ NO_SESSIONS_ON_HOME }}
    </p>
    <ul v-else class="project-rows">
      <SessionRow
        v-for="row in project.rows"
        :key="sessionId(row.session.key)"
        :node="row"
        @mark-read="emit('markRead', $event)"
      />
    </ul>
    <p v-if="project.hiddenEnded > 0" class="project-more" data-test="project-more">
      {{ hiddenEndedText(project.hiddenEnded) }}
    </p>
  </article>
</template>

<style scoped>
.project {
  display: flex;
  flex-direction: column;
  min-width: 0;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface);
}

/*
 * The summary sits beside the name, or below it when the card is too narrow for both (a narrow
 * window, a long name), so the name never breaks into fragments to make room.
 */
.project-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 2px 12px;
  padding: 14px 16px 10px;
}

.project-names {
  display: flex;
  flex: 1 1 14rem;
  flex-direction: column;
  min-width: 0;
}

.project-name {
  font-size: var(--text-md);
  font-weight: var(--weight-semibold);
  overflow-wrap: anywhere;
}

.project-path {
  overflow: hidden;
  color: var(--color-subtle);
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* The summary, then the pin button. The header's 10 px bottom padding keeps the button's 44 px
   hit area (Q31), 4 px past its edge, off the first row. */
.project-end {
  display: flex;
  align-items: center;
  gap: 8px;
}

.project-none {
  padding: 0 16px 14px;
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

.project-summary {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.project-rows {
  margin: 0;
  padding: 0 6px 8px;
  list-style: none;
}

/* Lines up with the rows' titles: card padding, row padding, pill column and gap. */
.project-more {
  padding: 0 16px 12px calc(6px + 10px + 104px + 10px);
  color: var(--color-subtle);
  font-size: var(--text-xs);
}
</style>
