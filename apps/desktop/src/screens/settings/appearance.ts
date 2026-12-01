import { setTheme, type Theme, type ThemeChoice, useTheme } from '@nakama/ui/styles/theme';

import { readPreference, STORAGE_KEYS, writePreference } from '../../shell/storage';

export interface AppearanceOption {
  readonly value: ThemeChoice;
  readonly label: string;
}

/** Settings › Appearance's choices, in the order drawn (PRD 06, FR-12). */
export const APPEARANCE_OPTIONS: readonly AppearanceOption[] = [
  { value: 'light', label: 'Light' },
  { value: 'system', label: 'System' },
  { value: 'dark', label: 'Dark' },
];

function isThemeChoice(value: string | null): value is ThemeChoice {
  return value === 'light' || value === 'system' || value === 'dark';
}

/** The saved choice; System when nothing (or something unknown) was saved. */
export function savedAppearance(): ThemeChoice {
  const saved = readPreference(STORAGE_KEYS.appearance);
  return isThemeChoice(saved) ? saved : 'system';
}

/** Applies a choice at once and saves it, so it survives a restart (PRD 06, AC-5). */
export function chooseAppearance(choice: ThemeChoice): void {
  setTheme(choice);
  writePreference(STORAGE_KEYS.appearance, choice);
}

/** What System currently follows, said in words beside the choice. */
export function systemText(system: Theme): string {
  return `System follows your Mac, which is in ${system === 'dark' ? 'Dark' : 'Light'} mode now.`;
}

/** Settings › Appearance's state: the current choice, what System follows, and how to change it. */
export function useAppearance() {
  const { choice, system } = useTheme();
  return { choice, system, choose: chooseAppearance };
}
