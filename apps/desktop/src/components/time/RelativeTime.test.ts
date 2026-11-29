import { enableAutoUnmount, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h, nextTick } from 'vue';

import { axeViolations, rootElement } from '../../test-utils/axe';
import RelativeTime from './RelativeTime.vue';
import { TICK_MS } from './useNow';
import { useRelativeTime } from './useRelativeTime';

enableAutoUnmount(afterEach);

const START = Date.parse('2026-11-29T12:00:00Z');
/** An instant `ms` before the test's start, in epoch microseconds. */
const before = (ms: number): number => (START - ms) * 1000;

/** Advances the clock, letting Vue flush its updates after every timer that fires. */
async function tick(ms: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  await nextTick();
}

const visible = (wrapper: VueWrapper): string => wrapper.find('[aria-hidden="true"]').text();
const spoken = (wrapper: VueWrapper): string => wrapper.find('.visually-hidden').text();

describe('RelativeTime', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(START);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows the time since an instant and keeps it live on the clock', async () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: before(40_000) } });
    expect(visible(wrapper)).toBe('40s');
    expect(spoken(wrapper)).toBe('40 seconds');

    await tick(19_000);
    expect(visible(wrapper)).toBe('59s');

    await tick(1000);
    expect(visible(wrapper)).toBe('1m');
    expect(spoken(wrapper)).toBe('1 minute');

    await tick(59 * 60_000);
    expect(visible(wrapper)).toBe('1h');
  });

  it('marks the instant up as a time element', () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: before(4 * 60_000) } });

    expect(rootElement(wrapper).tagName).toBe('TIME');
    expect(wrapper.attributes('datetime')).toBe('2026-11-29T11:56:00.000Z');
  });

  it('adds "ago" on request', () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: before(30_000), ago: true } });

    expect(visible(wrapper)).toBe('30s ago');
    expect(spoken(wrapper)).toBe('30 seconds ago');
  });

  it('shows "just now", with no datetime, when the instant is not a number', () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: Number.NaN, ago: true } });

    expect(visible(wrapper)).toBe('just now');
    expect(spoken(wrapper)).toBe('just now');
    expect(wrapper.attributes('datetime')).toBeUndefined();
  });

  it('shows "just now" for an instant under a second ago or in the future', async () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: before(-3000), ago: true } });
    expect(visible(wrapper)).toBe('just now');

    await wrapper.setProps({ sinceUs: before(400) });
    expect(visible(wrapper)).toBe('just now');

    await tick(TICK_MS);
    expect(visible(wrapper)).toBe('1s ago');
  });

  it('follows a new instant', async () => {
    const wrapper = mount(RelativeTime, { props: { sinceUs: before(2 * 60 * 60_000) } });
    await wrapper.setProps({ sinceUs: before(5000) });

    expect(visible(wrapper)).toBe('5s');
  });

  it('shares one clock between every time on screen and stops it when none is left', () => {
    const wrappers = [1000, 60_000, 3_600_000].map((ms) =>
      mount(RelativeTime, { props: { sinceUs: before(ms) } }),
    );
    expect(vi.getTimerCount()).toBe(1);

    for (const wrapper of wrappers) wrapper.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('re-renders only when its text changes, and never re-renders the screen around it', async () => {
    let timeRenders = 0;
    const Time = defineComponent({
      setup() {
        const { short } = useRelativeTime(before(90_000));
        return () => {
          timeRenders++;
          return h('span', short.value);
        };
      },
    });
    let screenRenders = 0;
    const Screen = defineComponent({
      setup: () => () => {
        screenRenders++;
        return h('main', [h(Time), h(RelativeTime, { sinceUs: before(10_000) })]);
      },
    });

    const wrapper = mount(Screen);
    expect(wrapper.find('span').text()).toBe('1m');

    // 1m30s to 1m59s: thirty ticks, and the text stays "1m".
    await tick(29 * TICK_MS);
    expect(wrapper.find('span').text()).toBe('1m');
    expect(timeRenders).toBe(1);

    await tick(TICK_MS);
    expect(wrapper.find('span').text()).toBe('2m');
    expect(timeRenders).toBe(2);
    expect(screenRenders).toBe(1);
  });

  it('has no axe violations in either theme', async () => {
    // axe schedules its own work on timers.
    vi.useRealTimers();
    const wrapper = mount(
      {
        render: () =>
          h('p', ['Updated ', h(RelativeTime, { sinceUs: before(120_000), ago: true })]),
      },
      { attachTo: document.body },
    );

    expect(await axeViolations(rootElement(wrapper))).toEqual([]);
  });
});
