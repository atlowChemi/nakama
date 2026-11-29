<script setup lang="ts">
import ProjectCard from './ProjectCard.vue';
import { sessionsErrorText } from './projects';
import { useProjects } from './useProjects';

const { projects, hasSessions, loading, error } = useProjects();
</script>

<template>
  <section class="projects" aria-labelledby="projects-heading" :aria-busy="loading">
    <h2 id="projects-heading">Projects</h2>
    <p v-if="error" class="projects-error" role="alert">{{ sessionsErrorText(error) }}</p>
    <div v-if="projects.length > 0" class="projects-grid">
      <ProjectCard v-for="project in projects" :key="project.id" :project />
    </div>
    <div v-else-if="!loading && !error" class="projects-empty" data-test="projects-empty">
      <template v-if="hasSessions">
        <p class="projects-empty-title">No recent sessions</p>
        <p class="projects-empty-hint">
          Projects leave Home a day after their last session ended. Start <code>claude</code> in a
          terminal to begin another.
        </p>
      </template>
      <template v-else>
        <p class="projects-empty-title">No sessions yet</p>
        <p class="projects-empty-hint">
          Start <code>claude</code> in a terminal and the session shows up here, under its project.
        </p>
      </template>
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
</style>
