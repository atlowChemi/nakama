<script setup lang="ts">
import HomeScreen from './screens/home/HomeScreen.vue';
</script>

<template>
  <!-- Home is the only screen until SHL-2 puts the window shell (sidebar, routes) around it. -->
  <main class="app-main">
    <HomeScreen />
  </main>
</template>

<style scoped>
.app-main {
  min-height: 100vh;
  background: var(--color-bg);
}
</style>
