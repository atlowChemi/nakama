import { computed, readonly, ref } from 'vue';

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

// One theme for the whole app: every useTheme() caller shares this state.
const choice = ref<ThemeChoice>('system');
const system = ref<Theme>('light');
const theme = computed<Theme>(() => (choice.value === 'system' ? system.value : choice.value));
let watching = false;

/** Starts tracking the Mac's appearance, once, for the life of the app. */
function watchSystem() {
  if (watching) return;
  watching = true;
  const media = window.matchMedia(DARK_QUERY);
  system.value = media.matches ? 'dark' : 'light';
  media.addEventListener('change', (event) => {
    system.value = event.matches ? 'dark' : 'light';
  });
}

/**
 * Sets the app's theme and applies it to the root element. This is the only place the choice
 * changes: call it once at startup with the saved choice, and again from Settings › Appearance.
 * Persisting the choice is up to the caller (SHL-2).
 */
export function setTheme(next: ThemeChoice) {
  choice.value = next;
  applyTheme(next);
}

/**
 * Reads the app's theme: `choice` (Light, System or Dark), `system` (the Mac's appearance, live, so
 * the System option can say which it currently is) and `theme` (the one shown). Calling it changes
 * nothing; use `setTheme` to change the theme.
 */
export function useTheme() {
  watchSystem();
  return { choice: readonly(choice), system: readonly(system), theme, setTheme };
}
