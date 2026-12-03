import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect } from 'storybook/test';
import { h } from 'vue';

import DetailList from './DetailList.vue';
import type { DetailItem } from './details';
import DetailSection from './DetailSection.vue';

const ITEMS: DetailItem[] = [
  { id: 'state', label: 'State', value: 'Working' },
  { id: 'launcher', label: 'Launched by', value: 'Terminal' },
  { id: 'directory', label: 'Directory', value: '~/code/acme-api' },
  { id: 'mode', label: 'Mode', value: 'plan · high effort' },
  { id: 'process', label: 'Process', value: 'PID 17013 · alive' },
  { id: 'started', label: 'Started', value: '09:12' },
];

/** Facts as label and value pairs, as the details rail lists a session's (PRD 08 FR-10). */
const meta = {
  title: 'Components/Details/DetailList',
  component: DetailList,
  args: { items: ITEMS },
  render: (args) => ({
    setup: () => () => h('div', { style: { width: '260px' } }, [h(DetailList, args)]),
  }),
} satisfies Meta<typeof DetailList>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Default: Story = {};

/** In its section, under an overline heading, as the rail's "Session" part. */
export const InSection: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { width: '260px' } }, [
        h(DetailSection, { heading: 'Session' }, () => [h(DetailList, args)]),
      ]),
  }),
  play: async ({ canvasElement }) => {
    const section = canvasElement.querySelector('section')!;
    const heading = section.querySelector('h2')!;
    await expect(section.getAttribute('aria-labelledby')).toBe(heading.id);
  },
};

/** A long path wraps inside the column instead of widening it. */
export const LongValue: Story = {
  args: {
    items: [
      {
        id: 'directory',
        label: 'Directory',
        value: '~/code/clients/northwind/mobile-app-with-a-long-name/packages/notifications',
      },
    ],
  },
  play: async ({ canvasElement }) => {
    const list = canvasElement.querySelector<HTMLElement>('[data-test="detail-list"]')!;
    await expect(list.scrollWidth).toBeLessThanOrEqual(260);
  },
};

/** A value slot shows more than text: here a strong value. */
export const ValueSlot: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { width: '260px' } }, [
        h(DetailList, args, {
          value: ({ item }: { item: DetailItem }) =>
            item.id === 'state' ? h('strong', item.value) : item.value,
        }),
      ]),
  }),
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('dd strong')?.textContent).toBe('Working');
  },
};
