<script setup lang="ts">
import { computed } from 'vue';
import { RouterLink, useRoute } from 'vue-router';

import NakamaLogo from './NakamaLogo.vue';
import { ROUTES } from './router';
import ShellIcon from './ShellIcon.vue';
import { homeLabel, NAV_ITEMS, SETTINGS_ITEM, type SourceLine } from './sidebar';

const props = defineProps<{
  /** Shown as an icon rail. */
  collapsed: boolean;
  /** Sessions that need you, for Home's badge. */
  needsYou: number;
  /** The "Connected" footer's lines. */
  sources: readonly SourceLine[];
}>();

const emit = defineEmits<{ toggle: []; connect: [] }>();

const route = useRoute();
const current = computed(() => route.meta.section);
const toggleLabel = computed(() => (props.collapsed ? 'Expand sidebar' : 'Collapse sidebar'));
</script>

<template>
  <nav
    id="sidebar"
    class="sidebar"
    :class="{ 'sidebar--rail': collapsed }"
    aria-label="Sidebar"
    data-test="sidebar"
  >
    <div class="sidebar-top">
      <div class="brand">
        <NakamaLogo />
        <span class="brand-name" :class="{ 'visually-hidden': collapsed }">Nakama</span>
      </div>
      <button
        type="button"
        class="toggle"
        :aria-label="toggleLabel"
        :title="toggleLabel"
        aria-controls="sidebar"
        :aria-expanded="!collapsed"
        data-test="sidebar-toggle"
        @click="emit('toggle')"
      >
        <ShellIcon name="sidebar" />
      </button>
    </div>

    <ul class="nav-list" role="list">
      <li v-for="item in NAV_ITEMS" :key="item.section">
        <RouterLink v-slot="{ href, navigate }" :to="{ name: item.route }" custom>
          <a
            :href
            class="nav-link"
            :aria-current="current === item.section ? 'page' : undefined"
            :aria-label="item.section === 'home' ? homeLabel(needsYou) : undefined"
            :title="collapsed ? item.label : undefined"
            :data-test="`nav-${item.section}`"
            @click="navigate"
          >
            <ShellIcon :name="item.section" />
            <span class="nav-label">{{ item.label }}</span>
            <span
              v-if="item.section === 'home' && needsYou > 0"
              class="badge tabular"
              aria-hidden="true"
              data-test="needs-you-badge"
              >{{ needsYou }}</span
            >
          </a>
        </RouterLink>
      </li>
    </ul>

    <div class="sidebar-bottom">
      <section v-if="!collapsed" class="sources" aria-labelledby="sources-heading">
        <h2 id="sources-heading" class="overline sources-heading">Connected</h2>
        <ul class="sources-list" role="list" data-test="sources">
          <li v-for="(line, index) in sources" :key="index" class="source">
            <template v-if="line.kind === 'connected'">
              <!-- One line: Vue drops the whitespace between elements, so the separator carries it. -->
              <span class="source-line">
                <span class="source-name">{{ line.name }}</span>
                <span class="source-via">{{ ` · ${line.via}` }}</span>
              </span>
              <span v-if="line.note" class="source-note">{{ line.note }}</span>
            </template>
            <span v-if="line.kind === 'checking'" class="source-note">Checking…</span>
            <span v-if="line.kind === 'error'" class="source-note">{{ line.text }}</span>
            <template v-if="line.kind === 'none'">
              <span class="source-note">Nothing connected yet</span>
              <RouterLink v-slot="{ href }" :to="{ name: ROUTES.connect }" custom>
                <a
                  :href
                  class="source-connect"
                  data-test="sidebar-connect"
                  @click.prevent="emit('connect')"
                  >Connect Claude Code</a
                >
              </RouterLink>
            </template>
          </li>
        </ul>
      </section>

      <RouterLink v-slot="{ href, navigate }" :to="{ name: SETTINGS_ITEM.route }" custom>
        <a
          :href
          class="nav-link"
          :aria-current="current === SETTINGS_ITEM.section ? 'page' : undefined"
          :title="collapsed ? SETTINGS_ITEM.label : undefined"
          data-test="nav-settings"
          @click="navigate"
        >
          <ShellIcon name="settings" />
          <span class="nav-label">{{ SETTINGS_ITEM.label }}</span>
        </a>
      </RouterLink>
    </div>
  </nav>
</template>

<style scoped>
.sidebar {
  display: flex;
  flex-direction: column;
  gap: 16px;
  width: 232px;
  height: 100%;
  padding: 12px 12px 16px;
  border-right: 1px solid var(--color-border);
  background: var(--color-side);
  overflow-y: auto;
}

.sidebar--rail {
  width: 68px;
  align-items: center;
  padding-inline: 12px;
}

.sidebar-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: 44px;
}

.sidebar--rail .sidebar-top {
  flex-direction: column;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding-left: 8px;
  font-size: var(--text-md);
  font-weight: var(--weight-heading);
  letter-spacing: var(--tracking-snug);
}

.sidebar--rail .brand {
  padding-left: 0;
}

/* The sidebar toggle is 44 px, as designed. */
.toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  padding: 0;
  border: 0;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--color-muted);
}

.toggle:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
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
  display: flex;
  align-items: center;
  gap: 12px;
  min-height: 44px;
  padding: 0 12px;
  border-radius: var(--radius-sm);
  color: var(--color-muted);
  font-size: var(--text-base);
  font-weight: var(--weight-medium);
  text-decoration: none;
}

.nav-link:hover {
  background: var(--color-surface-2);
  color: var(--color-text);
  text-decoration: none;
}

.nav-link[aria-current='page'] {
  background: var(--color-surface);
  color: var(--color-text);
  box-shadow: 0 0 0 1px var(--color-border);
}

.nav-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sidebar--rail .nav-link {
  position: relative;
  justify-content: center;
  width: 44px;
  padding: 0;
}

.sidebar--rail .nav-label {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
}

/* Needs you count: amber, the color that means needs you. */
.badge {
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
}

.sidebar--rail .badge {
  position: absolute;
  top: 2px;
  right: -2px;
  min-width: 18px;
  padding: 0 4px;
  font-size: var(--text-2xs);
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
  gap: 6px;
  padding: 0 12px;
}

.sources-heading {
  color: var(--color-muted);
}

.source {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  font-size: var(--text-sm);
}

.source-name {
  font-weight: var(--weight-medium);
}

.source-via,
.source-note {
  color: var(--color-muted);
}

.source-note {
  font-size: var(--text-xs);
}

/* A 44 px tall target, drawn as a text link. */
.source-connect {
  display: inline-flex;
  align-items: center;
  min-height: 44px;
  font-weight: var(--weight-medium);
}
</style>
