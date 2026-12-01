<script setup lang="ts">
import Tooltip from '../../components/tooltip/Tooltip.vue';
import { sessionId } from '../../sessions/useSessions';
import { hiddenEndedText, type Project } from './projects';
import SessionRow from './SessionRow.vue';

defineProps<{ project: Project }>();
</script>

<template>
  <article class="project" data-test="project">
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
      <span class="project-summary" data-test="project-summary">{{ project.summary }}</span>
    </header>
    <ul class="project-rows">
      <SessionRow v-for="row in project.rows" :key="sessionId(row.session.key)" :node="row" />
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
