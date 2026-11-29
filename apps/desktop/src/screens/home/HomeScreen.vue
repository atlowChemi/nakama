<script setup lang="ts">
import ProjectsSection from './ProjectsSection.vue';
</script>

<template>
  <div class="home">
    <!-- HOM-2 adds the summary line and search field to this header. -->
    <header class="home-header">
      <h1>Home</h1>
    </header>
    <ProjectsSection />
  </div>
</template>

<style scoped>
.home {
  display: flex;
  flex-direction: column;
  gap: 28px;
  min-width: 0;
  padding: 28px 32px 48px;
}

/* Narrow windows (PRD 07 AC-6): less padding, so cards keep their width. */
@media (max-width: 600px) {
  .home {
    padding: 20px 16px 32px;
  }
}
</style>
