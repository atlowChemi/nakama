<script setup lang="ts">
import { useTemplateRef } from 'vue';

import ProjectCard from './ProjectCard.vue';
import { ATTENTION, type ConnectionState, NOT_REPORTING, sessionsErrorText } from './projects';
import { MASONRY_STYLE, useMasonry } from './useMasonry';
import { useProjects } from './useProjects';

const props = withDefaults(
  defineProps<{
    /** Whether Claude Code is connected to Nakama; unknown until the backend answers. */
    connection?: ConnectionState;
  }>(),
  { connection: 'unknown' },
);

const emit = defineEmits<{
  /**
   * The user asked to connect Claude Code (from the "Nothing connected" empty state), or to review
   * a connection that needs attention.
   */
  connect: [];
}>();

const { projects, empty, loading, error, hold } = useProjects(
  () => props.connection,
  useTemplateRef<HTMLElement>('section'),
);
const { ready: masonry } = useMasonry(useTemplateRef<HTMLElement>('grid'));
</script>

<template>
  <section
    ref="section"
    class="projects"
    aria-labelledby="projects-heading"
    :aria-busy="loading"
    @pointerenter="hold.onPointer"
    @pointermove="hold.onPointer"
    @pointerleave="hold.onPointer"
    @focusin="hold.onFocus"
    @focusout="hold.onFocus"
  >
    <!-- Sessions that end leave an hour later; while the pointer or focus is here, they wait. -->
    <h2 id="projects-heading">Projects</h2>
    <p v-if="error" class="projects-error" role="alert">{{ sessionsErrorText(error) }}</p>
    <!-- Temporary until Settings' Integrations section (INS-7a) shows the connection's health. -->
    <div v-if="connection === 'attention'" class="projects-attention" data-test="attention">
      <p class="projects-empty-title">{{ ATTENTION.title }}</p>
      <p class="projects-empty-hint">{{ ATTENTION.hint }}</p>
      <button type="button" class="btn projects-empty-action" @click="emit('connect')">
        {{ ATTENTION.action }}
      </button>
    </div>
    <!-- Connected, but Claude Code's sessions send nothing (Q40): its /doctor names the fix. -->
    <div
      v-else-if="connection === 'quiet'"
      class="projects-attention"
      data-test="not-reporting"
      role="status"
    >
      <p class="projects-empty-title">{{ NOT_REPORTING.title }}</p>
      <p class="projects-empty-hint">{{ NOT_REPORTING.hint }}</p>
    </div>
    <div
      v-if="projects.length > 0"
      ref="grid"
      class="projects-grid"
      :class="{ 'is-masonry': masonry }"
      :style="MASONRY_STYLE"
      data-test="projects-grid"
    >
      <ProjectCard v-for="project in projects" :key="project.id" :project />
    </div>
    <div v-else-if="!loading && !error" class="projects-empty" data-test="projects-empty">
      <p class="projects-empty-title">{{ empty.title }}</p>
      <p class="projects-empty-hint">{{ empty.hint }}</p>
      <p v-if="empty.note" class="projects-empty-note" data-test="projects-empty-note">
        {{ empty.note }}
      </p>
      <!-- Points to Connect, the review of what Nakama adds to Claude Code's settings. Onboarding
           (INS-6) takes over this button when it lands. -->
      <button
        v-if="connection === 'none'"
        type="button"
        class="btn btn-primary projects-empty-action"
        data-test="connect-claude-code"
        @click="emit('connect')"
      >
        Connect Claude Code
      </button>
    </div>
  </section>
</template>

<style scoped>
.projects {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/*
 * Cards wrap to one column in a narrow window; min() keeps a card from forcing a sideways scroll.
 * Each card is only as tall as its content (align-items: start), so useMasonry measures that.
 */
.projects-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(400px, 100%), 1fr));
  align-items: start;
  gap: var(--masonry-gap);
}

/*
 * Masonry once every card is measured: small rows and no row gap, each card spanning its height
 * plus the gap (useMasonry), so the next card in a column starts right below it.
 */
.projects-grid.is-masonry {
  grid-auto-rows: var(--masonry-row);
  row-gap: 0;
  /* Each span includes the gap below its card; the last card in a column needs none. */
  margin-block-end: calc(-1 * var(--masonry-gap));
}

.projects-empty,
.projects-attention {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 20px;
  border: 1px dashed var(--color-border);
  border-radius: var(--radius-lg);
}

.projects-attention {
  border-style: solid;
}

.projects-empty-title {
  font-weight: var(--weight-semibold);
}

.projects-empty-hint,
.projects-error {
  color: var(--color-muted);
}

.projects-empty-action {
  align-self: flex-start;
  margin-top: 8px;
}

.projects-empty-note {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}
</style>
