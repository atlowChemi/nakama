<script setup lang="ts">
defineProps<{
  /** What the list holds, for assistive technology, such as "Sessions that need you". */
  label: string;
}>();
</script>

<template>
  <!-- A list whose items collapse out when they leave (120 ms; at once with reduced motion), so a
       row answered elsewhere goes without a jump. The default slot takes keyed <li> items (a v-for
       with :key); a line separates them. Other attributes (data-test) go to the list. -->
  <ul class="collapse-list" :aria-label="label">
    <TransitionGroup name="collapse-list"><slot /></TransitionGroup>
  </ul>
</template>

<style>
/* Not scoped: the items and the transition's classes are the slot's. */
.collapse-list {
  margin: 0;
  padding: 0;
  list-style: none;
}

.collapse-list > li + li {
  border-top: 1px solid var(--color-border);
}

.collapse-list-leave-active {
  overflow: hidden;
  transition:
    opacity var(--duration-fast) var(--ease-standard),
    max-height var(--duration-fast) var(--ease-standard);
}

.collapse-list-leave-from {
  max-height: 400px;
}

.collapse-list-leave-to {
  max-height: 0;
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .collapse-list-leave-active {
    transition: none;
  }
}
</style>
