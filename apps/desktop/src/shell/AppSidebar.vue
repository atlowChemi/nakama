<script setup lang="ts">
import ConnectionDot from '@nakama/ui/sidebar/ConnectionDot.vue';
import NakamaLogo from '@nakama/ui/sidebar/NakamaLogo.vue';
import ShellIcon from '@nakama/ui/sidebar/ShellIcon.vue';
import Tooltip from '@nakama/ui/tooltip/Tooltip.vue';
import { computed } from 'vue';
import { RouterLink, useRoute } from 'vue-router';

import { ROUTES } from './router';
import {
  badgeText,
  homeLabel,
  NAV_ITEMS,
  SETTINGS_ITEM,
  type SourceLine,
  sourceTooltip,
  toggleLabel,
} from './sidebar';

const props = defineProps<{
  /** Shown as an icon rail. */
  collapsed: boolean;
  /** Sessions that need you, for Home's badge. */
  needsYou: number;
  /** The "Connections" footer's lines. */
  sources: readonly SourceLine[];
}>();

const emit = defineEmits<{ toggle: []; connect: [] }>();

const route = useRoute();
const current = computed(() => route.meta.section);
const toggleText = computed(() => toggleLabel(props.collapsed));

/** An item's name: its label, and for Home the Needs you count. */
function nameOf(section: string, label: string): string {
  return section === 'home' ? homeLabel(props.needsYou) : label;
}
</script>

<template>
  <!--
    One layout for both widths: every row keeps its place, the sidebar's width animates and the
    text fades, so nothing moves vertically when it collapses. In the rail, a tooltip names each
    icon (and is its accessible name).
  -->
  <nav
    id="sidebar"
    class="sidebar"
    :class="{ 'sidebar--rail': collapsed }"
    aria-label="Sidebar"
    data-test="sidebar"
  >
    <div class="brand">
      <NakamaLogo />
      <span class="brand-name fade">Nakama</span>
    </div>

    <ul class="nav-list" role="list">
      <li v-for="item in NAV_ITEMS" :key="item.section">
        <Tooltip
          v-slot="tip"
          :text="nameOf(item.section, item.label)"
          mode="label"
          placement="right"
          :disabled="!collapsed"
        >
          <RouterLink v-slot="{ href, navigate }" :to="{ name: item.route }" custom>
            <a
              :ref="tip.trigger"
              v-bind="tip.attrs"
              :href
              class="nav-link"
              :aria-current="current === item.section ? 'page' : undefined"
              :data-test="`nav-${item.section}`"
              @click="navigate"
            >
              <ShellIcon :name="item.section" />
              <!-- With a count, Home's name is one text: its visible label first (WCAG 2.5.3),
                   then the count, which the badge shows. -->
              <span v-if="item.section === 'home' && needsYou > 0" class="nav-label fade"
                ><span aria-hidden="true">{{ item.label }}</span
                ><span class="visually-hidden">{{ homeLabel(needsYou) }}</span></span
              >
              <span v-else class="nav-label fade">{{ item.label }}</span>
              <!-- Drawn by CSS from data-count, not text: the name has the exact count, and a
                   capped "99+" in the text would not match it (WCAG 2.5.3). -->
              <span
                v-if="item.section === 'home' && needsYou > 0"
                class="badge tabular"
                aria-hidden="true"
                :data-count="badgeText(needsYou)"
                data-test="needs-you-badge"
              ></span>
            </a>
          </RouterLink>
        </Tooltip>
      </li>
    </ul>

    <div class="sidebar-bottom">
      <!--
        One row per source, the same element at both widths: its dot sits in the icon column, so
        the rail keeps the dot (and a tooltip) while the text fades and is clipped. The row's text
        names the state once at either width; the dot and the tooltip only repeat it. A row with
        something to do is a link to the Connect review.
      -->
      <section class="sources" aria-labelledby="sources-heading" data-test="sources-section">
        <h2 id="sources-heading" class="overline sources-heading fade">Connections</h2>
        <ul class="sources-list" role="list" data-test="sources">
          <li v-for="line in sources" :key="line.name">
            <Tooltip
              v-slot="tip"
              :text="sourceTooltip(line)"
              mode="redundant"
              placement="right"
              :disabled="!collapsed"
            >
              <RouterLink
                v-if="line.action"
                v-slot="{ href }"
                :to="{ name: ROUTES.connect }"
                custom
              >
                <a
                  :ref="tip.trigger"
                  :href
                  class="source source--link"
                  data-test="sidebar-connect"
                  @click.prevent="emit('connect')"
                >
                  <span class="source-dot"
                    ><ConnectionDot :tone="line.tone" :shape="line.shape"
                  /></span>
                  <span class="source-text fade">
                    <span class="source-name">{{ line.name }}</span>
                    <span class="source-detail">{{ line.detail }}</span>
                    <span class="source-action">{{ line.action }}</span>
                  </span>
                </a>
              </RouterLink>
              <div v-else :ref="tip.trigger" class="source" data-test="source">
                <span class="source-dot"
                  ><ConnectionDot :tone="line.tone" :shape="line.shape"
                /></span>
                <span class="source-text fade">
                  <span class="source-name">{{ line.name }}</span>
                  <span class="source-detail">{{ line.detail }}</span>
                </span>
              </div>
            </Tooltip>
          </li>
        </ul>
      </section>

      <ul class="nav-list" role="list">
        <li>
          <Tooltip
            v-slot="tip"
            :text="SETTINGS_ITEM.label"
            mode="label"
            placement="right"
            :disabled="!collapsed"
          >
            <RouterLink v-slot="{ href, navigate }" :to="{ name: SETTINGS_ITEM.route }" custom>
              <a
                :ref="tip.trigger"
                v-bind="tip.attrs"
                :href
                class="nav-link"
                :aria-current="current === SETTINGS_ITEM.section ? 'page' : undefined"
                data-test="nav-settings"
                @click="navigate"
              >
                <ShellIcon name="settings" />
                <span class="nav-label fade">{{ SETTINGS_ITEM.label }}</span>
              </a>
            </RouterLink>
          </Tooltip>
        </li>
        <li>
          <Tooltip
            v-slot="tip"
            :text="toggleText"
            mode="label"
            placement="right"
            :disabled="!collapsed"
          >
            <button
              :ref="tip.trigger"
              v-bind="tip.attrs"
              type="button"
              class="nav-link toggle"
              data-test="sidebar-toggle"
              @click="emit('toggle')"
            >
              <ShellIcon name="sidebar" />
              <span class="nav-label fade">{{ toggleText }}</span>
            </button>
          </Tooltip>
        </li>
      </ul>
    </div>
    <!-- The sidebar's tooltips (the rail's names): see tooltipHost. -->
    <div data-tooltip-layer></div>
  </nav>
</template>

<style scoped>
/*
 * Geometry shared by both widths: 12 px padding, rows 13 px in from it, so an 18 px icon sits at
 * x = 25..43 (centre 34). The rail is 69 px: 12 + 44 + 12, plus the 1 px border, so its rows are
 * the full 44 px wide (Q31). Collapsing changes only the width (and fades text).
 */
.sidebar {
  display: flex;
  flex-direction: column;
  gap: 16px;
  width: 232px;
  height: 100%;
  padding: 12px 12px 16px;
  border-right: 1px solid var(--color-border);
  background: var(--color-side);
  overflow-x: hidden;
  overflow-y: auto;
}

.sidebar--rail {
  width: 69px;
}

.brand {
  display: flex;
  flex: none;
  align-items: center;
  gap: 10px;
  min-height: 44px;
  padding-left: 8px;
  font-size: var(--text-md);
  font-weight: var(--weight-heading);
  letter-spacing: var(--tracking-snug);
  white-space: nowrap;
}

.nav-list,
.sources-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

/* Rows are drawn 40 px; Q31 grows them to 44 px. */
.nav-link {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-height: 44px;
  padding: 0 13px;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-muted);
  font-size: var(--text-base);
  font-weight: var(--weight-medium);
  text-align: start;
  text-decoration: none;
  white-space: nowrap;
}

.nav-link:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
  text-decoration: none;
}

.nav-link[aria-current='page'] {
  background: var(--color-surface);
  color: var(--color-text);
  box-shadow: inset 0 0 0 1px var(--color-border);
}

/* Only the label is clipped (as the rail narrows), never the row: the badge must stay whole. */
.nav-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
}

/* Text that fades out in the rail. It stays in the DOM, so rows never change height. */
.sidebar--rail .fade {
  opacity: 0;
}

/* Needs you count: amber, the color that means needs you. At the row's end, or on the icon. */
.badge {
  position: absolute;
  top: 50%;
  left: calc(100% - 12px);
  min-width: 20px;
  padding: 1px 6px;
  border: 1px solid var(--color-amber-border);
  border-radius: var(--radius-full);
  background: var(--color-amber-bg);
  color: var(--color-amber);
  font-size: var(--text-xs);
  font-weight: var(--weight-semibold);
  line-height: 16px;
  text-align: center;
  transform: translate(-100%, -50%);
}

.badge::after {
  content: attr(data-count);
}

/* On the icon's top-right corner, a size smaller, so the icon stays recognisable: it overlaps
   only the icon's corner. From x = 12 + 22 = 34, even "99+" (about 27 px) ends by 61, clear of
   the rail's 1 px border at 68. */
.sidebar--rail .badge {
  top: -2px;
  left: 22px;
  min-width: 18px;
  padding: 0 4px;
  font-size: var(--text-2xs);
  transform: none;
}

.sidebar-bottom {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-top: auto;
}

.sources {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.sources-heading {
  padding-left: 13px;
  color: var(--color-muted);
  white-space: nowrap;
}

/* A row like the nav rows: 44 px or more, the dot centred in the 18 px icon column at x = 34, on
   the name's line. Name, state and action each have a line, so none is cut off at 232 px. */
.source {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  width: 100%;
  min-height: 44px;
  padding: 4px 13px;
  border-radius: var(--radius-sm);
  color: var(--color-text);
  font-size: var(--text-sm);
  text-decoration: none;
  white-space: nowrap;
}

.source--link:hover {
  background: var(--color-surface-2);
  text-decoration: none;
}

.source-dot {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 18px;
  /* One line of the name (13 px at 1.45), so the dot sits beside it. */
  height: 19px;
}

/* Only the text is clipped as the rail narrows; the dot stays whole. */
.source-text {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
}

.source-name {
  font-weight: var(--weight-medium);
}

.source-detail {
  color: var(--color-muted);
  font-size: var(--text-xs);
}

.source-action {
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  text-decoration: underline;
  text-underline-offset: 0.15em;
}

.source--link:hover .source-action {
  text-decoration-thickness: 2px;
}

/* Motion only when it is welcome; with reduced motion the switch is instant. */
@media (prefers-reduced-motion: no-preference) {
  .sidebar {
    transition: width var(--duration-base) var(--ease-standard);
  }

  .fade {
    transition: opacity var(--duration-base) var(--ease-standard);
  }

  .badge {
    transition:
      left var(--duration-base) var(--ease-standard),
      top var(--duration-base) var(--ease-standard),
      transform var(--duration-base) var(--ease-standard),
      padding var(--duration-base) var(--ease-standard),
      font-size var(--duration-base) var(--ease-standard);
  }
}
</style>
