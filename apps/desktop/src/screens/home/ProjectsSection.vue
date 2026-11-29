<script setup lang="ts">
import ProjectCard from './ProjectCard.vue';
import { type ConnectionState, sessionsErrorText } from './projects';
import { useProjects } from './useProjects';

const props = withDefaults(
  defineProps<{
    /** Whether Claude Code is connected to Nakama; unknown until INS-3 can tell. */
    connection?: ConnectionState;
  }>(),
  { connection: 'unknown' },
);

const { projects, empty, loading, error } = useProjects(() => props.connection);
</script>

<template>
  <section class="projects" aria-labelledby="projects-heading" :aria-busy="loading">
    <h2 id="projects-heading">Projects</h2>
    <p v-if="error" class="projects-error" role="alert">{{ sessionsErrorText(error) }}</p>
    <div v-if="projects.length > 0" class="projects-grid">
      <ProjectCard v-for="project in projects" :key="project.id" :project />
    </div>
    <div v-else-if="!loading && !error" class="projects-empty" data-test="projects-empty">
      <p class="projects-empty-title">{{ empty.title }}</p>
      <p class="projects-empty-hint">{{ empty.hint }}</p>
      <p v-if="empty.note" class="projects-empty-note" data-test="projects-empty-note">
        {{ empty.note }}
      </p>
    </div>
  </section>
</template>

<style scoped>
.projects {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

/* Cards wrap to one column in a narrow window; min() keeps a card from forcing a sideways scroll. */
.projects-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(400px, 100%), 1fr));
  gap: 12px;
}

.projects-empty {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 20px;
  border: 1px dashed var(--color-border);
  border-radius: var(--radius-lg);
}

.projects-empty-title {
  font-weight: var(--weight-semibold);
}

.projects-empty-hint,
.projects-error {
  color: var(--color-muted);
}

.projects-empty-note {
  color: var(--color-subtle);
  font-size: var(--text-xs);
}
</style>
