import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { h } from 'vue';

import type { SourceShape, SourceTone } from './connection';
import ConnectionDot from './ConnectionDot.vue';
import { ICON_PATHS, type IconName } from './icons';
import NakamaLogo from './NakamaLogo.vue';
import ShellIcon from './ShellIcon.vue';

function isIconName(name: string): name is IconName {
  return name in ICON_PATHS;
}

/** Every icon there is. */
const ICONS = Object.keys(ICON_PATHS).filter(isIconName);

const DOTS: readonly { tone: SourceTone; shape: SourceShape; label: string }[] = [
  { tone: 'connected', shape: 'solid', label: 'Connected' },
  { tone: 'attention', shape: 'ring-dot', label: 'Needs attention' },
  { tone: 'off', shape: 'ring', label: 'Not connected' },
  { tone: 'off', shape: 'dash', label: 'Unknown' },
];

/** The sidebar's drawing parts: the logo, the section icons and the connection dots. */
const meta = {
  title: 'Components/Sidebar/Parts',
  component: NakamaLogo,
} satisfies Meta<typeof NakamaLogo>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Logo: Story = {};

/** Every icon, with its name beside it (the icons themselves are decorative). */
export const Icons: Story = {
  render: () => ({
    setup: () => () =>
      h(
        'ul',
        { class: 'sb-row', role: 'list' },
        ICONS.map((name) =>
          h('li', { key: name, style: { display: 'flex', gap: '6px' } }, [
            h(ShellIcon, { name }),
            name,
          ]),
        ),
      ),
  }),
};

/** A connection's state as a dot: shape and tone, never tone alone. */
export const ConnectionDots: Story = {
  render: () => ({
    setup: () => () =>
      h(
        'ul',
        { class: 'sb-row', role: 'list' },
        DOTS.map(({ tone, shape, label }) =>
          h('li', { key: label, style: { display: 'flex', gap: '6px', alignItems: 'center' } }, [
            h(ConnectionDot, { tone, shape }),
            label,
          ]),
        ),
      ),
  }),
};
