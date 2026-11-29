import { computed, getCurrentScope, onScopeDispose, readonly, ref, type Ref } from 'vue';

/** The Appearance choice in Settings: a fixed theme, or follow the Mac. */
export type ThemeChoice = 'light' | 'system' | 'dark';

/** The theme actually shown. */
export type Theme = 'light' | 'dark';

const DARK_QUERY = '(prefers-color-scheme: dark)';

/**
 * Applies a theme choice to the root element. `light` and `dark` set `data-theme`, which tokens.css
 * turns into a fixed `color-scheme`; `system` removes it, so the Mac's appearance decides.
 */
export function applyTheme(choice: ThemeChoice, root: HTMLElement = document.documentElement) {
  if (choice === 'system') {
    root.removeAttribute('data-theme');
  } else {
    root.dataset['theme'] = choice;
  }
}

/**
 * The theme mechanism for Settings › Appearance: `setTheme` applies a choice, and `system` tracks
 * the Mac's appearance live so the System option can say which it currently is, and `theme` is
 * the one shown. Persisting the choice is up to the caller (SHL-2).
 */
export function useTheme(initial: ThemeChoice = 'system') {
  const choice = ref<ThemeChoice>(initial);
  const media = window.matchMedia(DARK_QUERY);
  const system: Ref<Theme> = ref(media.matches ? 'dark' : 'light');

  const onChange = (event: MediaQueryListEvent) => {
    system.value = event.matches ? 'dark' : 'light';
  };
  media.addEventListener('change', onChange);
  if (getCurrentScope()) {
    onScopeDispose(() => media.removeEventListener('change', onChange));
  }

  function setTheme(next: ThemeChoice) {
    choice.value = next;
    applyTheme(next);
  }

  const theme = computed<Theme>(() => (choice.value === 'system' ? system.value : choice.value));

  applyTheme(initial);

  return { choice: readonly(choice), system: readonly(system), theme, setTheme };
}
