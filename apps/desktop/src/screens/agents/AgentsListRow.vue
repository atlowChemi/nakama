<script setup lang="ts">
import { STATUS_APPEARANCE } from '@nakama/ui/status/status';
import StatusDot from '@nakama/ui/status/StatusDot.vue';
import ToolTag from '@nakama/ui/tags/ToolTag.vue';
import RelativeTime from '@nakama/ui/time/RelativeTime.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed } from 'vue';
import { RouterLink } from 'vue-router';

import { ROUTES } from '../../shell/router';
import { SUB_AGENT } from '../home/needs';
import { type AgentRow, LEFT_LABEL, LEFT_NOTE, moreWaitsLabel, moreWaitsText } from './list';

const props = withDefaults(
  defineProps<{
    row: AgentRow;
    /** Whether the route selects this session: its conversation is the one open. */
    selected: boolean;
    /** Whether the row left the list while the pointer or focus kept it in place (FR-8). */
    left?: boolean;
  }>(),
  { left: false },
);

const tone = computed(() => STATUS_APPEARANCE[props.row.display].tone);
const to = computed(() => ({
  name: ROUTES.session,
  params: { source: props.row.key.source, id: props.row.key.id },
}));
</script>

<template>
  <!-- A row as on the Agents board: status dot, title and time, the status with project, tool and
       launcher, then a one-line preview. A link to the session's route; the selected one is the
       current page (RouterLink sets aria-current), highlighted. -->
  <li>
    <RouterLink
      class="agent-row"
      :class="{
        'agent-row--selected': selected,
        'agent-row--unread': row.display === 'unread',
        'agent-row--left': left,
      }"
      :to
      :data-id="row.id"
      :data-status="row.display"
      :data-left="left || undefined"
      data-test="agent-row"
    >
      <StatusDot class="agent-row-dot" :status="row.status" :unread="row.unread" decorative />
      <span class="agent-row-text">
        <span class="agent-row-head">
          <!-- Text cut off with an ellipsis shows in full in a tooltip; screen readers already get
               it in full, so the tooltips are hidden from them. -->
          <Tooltip
            v-slot="tip"
            :text="row.title"
            mode="redundant"
            only-when-truncated
            on-focus-within
          >
            <span :ref="tip.trigger" class="agent-row-title" data-test="agent-row-title">{{
              row.title
            }}</span>
          </Tooltip>
          <span v-if="left" class="agent-row-time" data-test="agent-row-left"
            >{{ LEFT_LABEL }}<span class="visually-hidden">. {{ LEFT_NOTE }}</span></span
          >
          <RelativeTime
            v-else
            class="agent-row-time"
            :since-us="row.sinceUs"
            data-test="agent-row-time"
          />
        </span>
        <span class="agent-row-meta" data-test="agent-row-meta">
          <span class="agent-row-status" :class="`tone--${tone}`" data-test="agent-row-status">{{
            row.statusLabel
          }}</span>
          <span class="agent-row-project" data-test="agent-row-project"
            ><span aria-hidden="true">· </span><span class="visually-hidden">, </span
            >{{ row.project }}</span
          >
          <ToolTag v-if="row.tool" :name="row.tool.name" :description="row.tool.description" />
          <span v-if="row.launcher" class="agent-row-launcher" data-test="agent-row-launcher"
            ><span aria-hidden="true">· </span><span class="visually-hidden">, </span
            >{{ row.launcher }}</span
          >
        </span>
        <!-- While it needs you: which wait the ask is (a sub-agent's is tagged), and how many more
             the session has (Q53: each is a card of its own on Home). -->
        <span class="agent-row-line">
          <span v-if="row.subAgent" class="agent-row-tag" data-test="agent-row-sub-agent"
            >{{ SUB_AGENT }}<span class="visually-hidden">: </span></span
          >
          <Tooltip v-slot="tip" :text="row.preview" mode="redundant" only-when-truncated>
            <span :ref="tip.trigger" class="agent-row-preview" data-test="agent-row-preview">{{
              row.preview
            }}</span>
          </Tooltip>
          <span v-if="row.moreWaits > 0" class="agent-row-more" data-test="agent-row-more"
            ><span aria-hidden="true">{{ moreWaitsText(row.moreWaits) }}</span
            ><span class="visually-hidden">, {{ moreWaitsLabel(row.moreWaits) }}</span></span
          >
        </span>
      </span>
    </RouterLink>
  </li>
</template>

<style scoped>
.agent-row {
  display: flex;
  gap: 10px;
  padding: 10px;
  border-radius: var(--radius-md);
  color: var(--color-text);
  text-decoration: none;
  /* Status dots in lists are 8 px (StatusDot). */
  --status-dot-size: 8px;
}

.agent-row:hover {
  /* The tool tag is filled with this surface: on a hovered or selected row it takes the page's. */
  --tool-tag-bg: var(--color-bg);
  background: var(--color-surface-2);
  text-decoration-line: none;
}

.agent-row--selected {
  --tool-tag-bg: var(--color-bg);
  background: var(--color-surface-2);
}

/* Centred on the title's first line. */
.agent-row-dot {
  margin-top: 6px;
}

.agent-row-text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.agent-row-head {
  display: flex;
  justify-content: space-between;
  gap: 8px;
}

.agent-row-title {
  overflow: hidden;
  font-weight: var(--weight-semibold);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.agent-row-time {
  flex: none;
  color: var(--color-subtle);
  font-size: var(--text-xs);
}

/* The status in its colour, then project, tool and launcher in the quiet one, on one line. */
.agent-row-meta {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  color: var(--color-subtle);
  font-size: var(--text-xs);
  white-space: nowrap;
}

.agent-row-status {
  flex: none;
  font-weight: var(--weight-semibold);
}

/* The project gives way first, then the launcher. */
.agent-row-project {
  flex: 0 100 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.agent-row-launcher {
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.agent-row-meta :deep(.tool-tag) {
  flex: none;
}

.tone--needs-you {
  color: var(--color-amber);
}

.tone--working {
  color: var(--color-blue);
}

.tone--idle,
.tone--ended {
  color: var(--color-muted);
}

/* Unread is no status hue (SHL-D2): the text colour. */
.tone--unread {
  color: var(--color-text);
}

/* A row that left the list: quiet until the hold ends and it goes. */
.agent-row--left .agent-row-title {
  color: var(--color-muted);
}

.agent-row-line {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.agent-row-tag,
.agent-row-more {
  flex: none;
  color: var(--color-muted);
  font-size: var(--text-2xs);
}

.agent-row-tag {
  padding: 0 4px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xs);
}

.agent-row-preview {
  min-width: 0;
  overflow: hidden;
  color: var(--color-muted);
  font-size: var(--text-xs);
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
