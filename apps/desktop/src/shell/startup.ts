import { setTheme } from '@nakama/ui/styles/theme';

import { savedAppearance } from '../screens/settings/appearance';
import { startRoute } from './router';

/**
 * Runs before the app mounts: applies the saved appearance (so the first paint is in the right
 * theme) and, unless the window was opened on a route, puts the last screen in the URL for the
 * router to start on (PRD 06, FR-11).
 */
export function startShell(
  location: Pick<Location, 'hash'> = window.location,
  history: Pick<History, 'state' | 'replaceState'> = window.history,
): void {
  setTheme(savedAppearance());
  const start = startRoute(location.hash);
  if (start && location.hash !== `#${start}`) history.replaceState(history.state, '', `#${start}`);
}
