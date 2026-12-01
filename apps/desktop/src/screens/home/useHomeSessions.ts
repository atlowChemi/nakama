import { type InjectionKey, inject, provide } from 'vue';

import { type Sessions, useSessions } from '../../sessions/useSessions';

const HOME_SESSIONS: InjectionKey<Sessions> = Symbol('home-sessions');

/**
 * Loads the sessions once for the whole Home screen and shares them with its sections, so the
 * header, the counts and Projects read one list and one listener. Call it in the screen's setup.
 */
export function provideHomeSessions(): Sessions {
  const sessions = useSessions();
  provide(HOME_SESSIONS, sessions);
  return sessions;
}

/**
 * The sessions Home shares ({@link provideHomeSessions}), or a list of its own for a section
 * mounted outside Home (its tests). Call it in a component's setup.
 */
export function useHomeSessions(): Sessions {
  return inject(HOME_SESSIONS, null) ?? useSessions();
}
