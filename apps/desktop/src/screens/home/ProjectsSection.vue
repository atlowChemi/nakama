<script setup lang="ts">
import EmptyState from '@nakama/ui/blocks/EmptyState.vue';
import MasonryGrid from '@nakama/ui/masonry/MasonryGrid.vue';
import { useTemplateRef } from 'vue';

import ProjectCard from './ProjectCard.vue';
import { ATTENTION, type ConnectionState, NOT_REPORTING, sessionsErrorText } from './projects';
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

const { projects, empty, loading, error, hold, pinError, markError, markRead, togglePin } =
  useProjects(
    () => props.connection,
    useTemplateRef<HTMLElement>('section'),
    useTemplateRef<HTMLElement>('heading'),
  );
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
    <h2 id="projects-heading" ref="heading" tabindex="-1" class="projects-heading">Projects</h2>
    <p v-if="error" class="projects-error" role="alert">{{ sessionsErrorText(error) }}</p>
    <p v-if="pinError" class="projects-error" role="alert" data-test="pin-error">{{ pinError }}</p>
    <p v-if="markError" class="projects-error" role="alert" data-test="mark-error">
      {{ markError }}
    </p>
    <!-- Temporary until Settings' Integrations section (INS-7a) shows the connection's health. -->
    <EmptyState
      v-if="connection === 'attention'"
      tone="notice"
      :title="ATTENTION.title"
      :hint="ATTENTION.hint"
      data-test="attention"
    >
      <template #action>
        <button type="button" class="btn" @click="emit('connect')">{{ ATTENTION.action }}</button>
      </template>
    </EmptyState>
    <!-- Connected, but Claude Code's sessions send nothing (Q40): its /doctor names the fix. -->
    <EmptyState
      v-else-if="connection === 'quiet'"
      tone="notice"
      :title="NOT_REPORTING.title"
      :hint="NOT_REPORTING.hint"
      data-test="not-reporting"
      role="status"
    />
    <MasonryGrid v-if="projects.length > 0" data-test="projects-grid">
      <ProjectCard
        v-for="project in projects"
        :key="project.id"
        :project
        @toggle-pin="togglePin(project.id)"
        @mark-read="markRead"
      />
    </MasonryGrid>
    <EmptyState
      v-else-if="!loading && !error"
      :title="empty.title"
      :hint="empty.hint"
      :note="empty.note"
      data-test="projects-empty"
    >
      <!-- Points to Connect, the review of what Nakama adds to Claude Code's settings. Onboarding
           (INS-6) takes over this button when it lands. -->
      <template v-if="connection === 'none'" #action>
        <button
          type="button"
          class="btn btn-primary"
          data-test="connect-claude-code"
          @click="emit('connect')"
        >
          Connect Claude Code
        </button>
      </template>
    </EmptyState>
  </section>
</template>

<style scoped>
.projects {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.projects-heading:focus {
  outline: none;
}

.projects-heading:focus-visible {
  outline: 2px solid var(--color-focus-ring);
  outline-offset: 2px;
}

.projects-error {
  color: var(--color-muted);
}
</style>
