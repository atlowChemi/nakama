/**
 * The icons there are: the app's sections (Home, Summary, …), the sidebar toggle, and the panel
 * toggles of a screen: a panel on the start side (`sidebar`) or on the end side (`details`).
 */
export type IconName =
  | 'home'
  | 'summary'
  | 'agents'
  | 'usage'
  | 'stats'
  | 'settings'
  | 'sidebar'
  | 'details';

/**
 * Outline icons on a 24 px grid, drawn with a 1.75 px round stroke in the current text color.
 * Placeholders in the design's spirit until the canvas's own icons are exported.
 */
export const ICON_PATHS: Readonly<Record<IconName, readonly string[]>> = {
  home: ['M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1h-4.5v-5.5h-5V20H5a1 1 0 0 1-1-1z'],
  summary: ['M5 6h14', 'M5 12h14', 'M5 18h9'],
  agents: ['M5 5h14a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H10l-4 4v-4H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z'],
  usage: ['M4.5 17a7.5 7.5 0 1 1 15 0', 'M12 17l3.5-4.5'],
  stats: ['M6 20v-8', 'M12 20V5', 'M18 20v-5'],
  settings: ['M4 7h9', 'M17 7h3', 'M4 17h3', 'M11 17h9', 'M15 5v4', 'M9 15v4'],
  sidebar: ['M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z', 'M9 5v14'],
  details: ['M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z', 'M15 5v14'],
};
