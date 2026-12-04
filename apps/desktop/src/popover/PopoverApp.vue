<script setup lang="ts">
import { useTemplateRef } from 'vue';

import { commands } from '../bindings';
import NeedsPopover from './NeedsPopover.vue';
import { useContentHeight } from './useContentHeight';
import { onPopoverShown, usePopover, usePopoverKeys } from './usePopover';

const popover = usePopover();
usePopoverKeys(popover);

const page = useTemplateRef<HTMLElement>('page');
const view = useTemplateRef<InstanceType<typeof NeedsPopover>>('view');
// The window takes the page's natural height, up to its limit (popover.rs).
useContentHeight(page, (height) => {
  commands.popoverResize(height).catch(() => {
    // No backend (a browser): the page keeps its own size.
  });
});
onPopoverShown(() => view.value?.focusStart());
</script>

<template>
  <!-- The menu bar popover's page (popover.html), in its own window. -->
  <main ref="page" class="popover-page">
    <NeedsPopover
      ref="view"
      :rows="popover.rows.value"
      :count="popover.count.value"
      :quiet="popover.quiet.value"
      :connection="popover.connection.value"
      :error="popover.error.value"
      :loading="popover.loading.value"
      :reply-of="popover.replyOf"
      :answer-of="popover.answerOf"
      @open="popover.open"
      @decide="popover.decide"
      @answer="popover.answer"
      @open-app="popover.openApp"
      @connect="popover.connect"
      @quit="popover.quit"
    />
  </main>
</template>

<style>
/* The window is the panel: its corners are rounded by the window itself (popover.rs), so the page
   behind the panel's own rounded border is the panel's colour. */
html,
body {
  background: var(--color-surface);
}
</style>

<style scoped>
.popover-page {
  height: 100%;
}
</style>
