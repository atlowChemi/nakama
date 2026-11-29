<script setup lang="ts">
import { useId } from 'vue';

import type { DevBuildWarning, ReviewAction } from '../../bindings';

withDefaults(
  defineProps<{
    action: ReviewAction;
    warning: DevBuildWarning;
    /** 2 on the review screen, 3 inside the Disconnect dialog. */
    headingLevel?: 2 | 3;
  }>(),
  { headingLevel: 2 },
);

const titleId = useId();
</script>

<template>
  <!--
    A development build pointed at the real home (the maintainer's decision): say plainly what a
    Connect or Disconnect from it touches. NAKAMA_INSTALLER_HOME is the sandbox.
  -->
  <section class="dev-warning" :aria-labelledby="titleId" data-test="dev-warning">
    <component :is="`h${headingLevel}`" :id="titleId" class="dev-warning-title">
      Development build: real settings
    </component>
    <ul class="dev-warning-list">
      <li data-test="dev-warning-settings">
        {{ action === 'connect' ? 'Connecting' : 'Disconnecting' }} edits your real Claude Code
        settings, <code>{{ warning.settings }}</code>.
      </li>
      <li data-test="dev-warning-helper">
        The hooks run the debug helper, <code>{{ warning.helper }}</code>, not a released app.
      </li>
      <li data-test="dev-warning-records">
        Nakama’s install records go to <code>{{ warning.records }}</code>, the same folder the
        released app uses.
      </li>
    </ul>
    <p class="dev-warning-hint">
      To try this safely, start the app with <code>NAKAMA_INSTALLER_HOME</code> set to a test
      folder.
    </p>
  </section>
</template>

<style scoped>
.dev-warning {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 12px 16px;
  border: 1px solid var(--color-amber-border);
  border-radius: var(--radius-md);
  background: var(--color-amber-bg);
  color: var(--color-text);
  font-size: var(--text-sm);
}

.dev-warning-title {
  color: var(--color-amber);
  font-size: var(--text-sm);
}

.dev-warning-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding-left: 18px;
}

.dev-warning code {
  overflow-wrap: anywhere;
}

.dev-warning-hint {
  color: var(--color-muted);
  font-size: var(--text-xs);
}
</style>
