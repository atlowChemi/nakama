import {
  createRouter,
  createWebHashHistory,
  type RouteLocationNormalized,
  type Router,
  type RouterHistory,
} from 'vue-router';

import AgentsScreen from '../screens/agents/AgentsScreen.vue';
import PlaceholderScreen from '../screens/placeholder/PlaceholderScreen.vue';
import SettingsScreen from '../screens/settings/SettingsScreen.vue';
import { readPreference, STORAGE_KEYS, writePreference } from './storage';
import ConnectView from './views/ConnectView.vue';
import HomeView from './views/HomeView.vue';

/** The sidebar's sections; every route belongs to one, which the sidebar marks as current. */
export type Section = 'home' | 'summary' | 'agents' | 'usage' | 'stats' | 'settings';

declare module 'vue-router' {
  interface RouteMeta {
    /** The sidebar entry this route belongs to. */
    section: Section;
    /** Whether reopening the window may come back here (not for one-off flows like Connect). */
    restorable: boolean;
  }
}

/** Route names, so code navigates by name and never by a hand-built path. */
export const ROUTES = {
  home: 'home',
  summary: 'summary',
  agents: 'agents',
  session: 'session',
  usage: 'usage',
  stats: 'stats',
  settings: 'settings',
  connect: 'connect',
} as const;

export type RouteName = (typeof ROUTES)[keyof typeof ROUTES];

/** The path of one session's conversation: `#/agents/<source>/<id>`, as Home's rows link it. */
export function sessionPath(source: string, id: string): string {
  return `/agents/${encodeURIComponent(source)}/${encodeURIComponent(id)}`;
}

/**
 * The window's routes. Hash history, so a route is a fragment of the app's one page
 * (`tauri://localhost/#/agents/claude_code/<id>`): the popover, notifications and search open them
 * by name, and Home's session rows link them as plain `#/…` hrefs.
 *
 * Home and Connect render through small views that take the shell's state (`shell/context.ts`);
 * Summary, Usage and Stats are placeholders until their plans build them.
 */
export function createAppRouter(history: RouterHistory = createWebHashHistory()): Router {
  return createRouter({
    history,
    routes: [
      {
        path: '/',
        name: ROUTES.home,
        component: HomeView,
        meta: { section: 'home', restorable: true },
      },
      {
        path: '/summary',
        name: ROUTES.summary,
        component: PlaceholderScreen,
        props: { screen: 'summary' },
        meta: { section: 'summary', restorable: true },
      },
      // Both render the one Agents screen, so moving between sessions keeps it (and its filter);
      // the second selects a session (PRD 08 FR-2).
      {
        path: '/agents',
        name: ROUTES.agents,
        component: AgentsScreen,
        props: { session: null },
        meta: { section: 'agents', restorable: true },
      },
      {
        path: '/agents/:source/:id',
        name: ROUTES.session,
        component: AgentsScreen,
        props: (route) => ({
          session: { source: String(route.params['source']), id: String(route.params['id']) },
        }),
        meta: { section: 'agents', restorable: true },
      },
      {
        path: '/usage',
        name: ROUTES.usage,
        component: PlaceholderScreen,
        props: { screen: 'usage' },
        meta: { section: 'usage', restorable: true },
      },
      {
        path: '/stats',
        name: ROUTES.stats,
        component: PlaceholderScreen,
        props: { screen: 'stats' },
        meta: { section: 'stats', restorable: true },
      },
      {
        path: '/settings',
        name: ROUTES.settings,
        component: SettingsScreen,
        meta: { section: 'settings', restorable: true },
      },
      {
        path: '/connect',
        name: ROUTES.connect,
        component: ConnectView,
        meta: { section: 'settings', restorable: false },
      },
      // An unknown route (a stale saved one, a link from an older version) opens Home.
      { path: '/:unknown(.*)*', redirect: '/' },
    ],
  });
}

/** Remembers each screen the window shows, so the next launch can reopen it. */
export function rememberLastScreen(router: Router): () => void {
  return router.afterEach((to: RouteLocationNormalized, _from, failure) => {
    if (failure || !to.meta.restorable) return;
    writePreference(STORAGE_KEYS.lastScreen, to.fullPath);
  });
}

/**
 * The route to open at launch: the one in the URL when the window was opened on one (a deep link),
 * else the last screen shown, else null for Home. `hash` is `location.hash`.
 */
export function startRoute(hash: string): string | null {
  const opened = hash.replace(/^#/, '');
  if (opened !== '' && opened !== '/') return opened;
  const saved = readPreference(STORAGE_KEYS.lastScreen);
  return saved?.startsWith('/') ? saved : null;
}
