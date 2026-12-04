import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent, waitFor } from 'storybook/test';
import { h } from 'vue';

import { LOAD_MARGIN_MS } from '../test-utils/layout';
import { AGENT_REPLY, HOSTILE_HTML, HOSTILE_LINKS, REMOTE_IMAGE } from './fixtures';
import Markdown from './Markdown.vue';

const ALLOWED = /^(?:https?:|mailto:)/u;

/** Links inside text are one line tall: spec question Q87 proposes WCAG 2.5.8's inline exception. */
const INLINE_LINKS = { hitAreas: { exempt: ['.md-link'] } };

/** What hostile markdown must never leave in the page (ADR 0003). */
async function expectInert(canvas: HTMLElement): Promise<void> {
  const root = canvas.querySelector('.markdown');
  if (!root) throw new Error('no markdown');
  await expect(root.querySelectorAll('script, img, iframe, object, embed, style')).toHaveLength(0);
  const handlers = [...root.querySelectorAll('*')].flatMap((element) =>
    [...element.attributes]
      .map((attribute) => attribute.name)
      .filter((name) => name.startsWith('on')),
  );
  await expect(handlers).toEqual([]);
  const refused = [...root.querySelectorAll('a')]
    .map((anchor) => anchor.getAttribute('href') ?? '')
    .filter((href) => !ALLOWED.test(href));
  await expect(refused).toEqual([]);
}

/**
 * An agent's markdown (ADR 0003), drawn from our own node tree: raw HTML is text, images are never
 * loaded, links are only http, https and mailto and open outside the app (`open-link`), and code
 * blocks are highlighted by Shiki once complete.
 */
const meta = {
  title: 'Components/Markdown/Markdown',
  component: Markdown,
  args: { source: AGENT_REPLY, streaming: false, 'onOpen-link': fn() },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '640px' } }, [h(Markdown, args)]),
  }),
} satisfies Meta<typeof Markdown>;

export default meta;
type Story = StoryObj<typeof meta>;

/** What agents write: headings, lists, a task list, highlighted code, a table, a quote, links. */
export const AgentReply: Story = {
  parameters: INLINE_LINKS,
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('h2')?.textContent).toBe('Done');
    const tasks = [...canvasElement.querySelectorAll('.md-task')].map((task) => task.textContent);
    await expect(tasks).toEqual(['Done: Tests pass', 'To do: Docs updated']);
    await expect(canvasElement.querySelector('table')).not.toBeNull();
    await waitFor(
      () => expect(canvasElement.querySelector('pre')).toHaveAttribute('data-highlighted', 'true'),
      { timeout: LOAD_MARGIN_MS },
    );
    const coloured = canvasElement.querySelector<HTMLElement>('pre span[style]');
    await expect(coloured?.style.color).toMatch(/^var\(--shiki-/u);
    await expectInert(canvasElement);
  },
};

/** A click on a link opens it outside the app: the page itself never navigates. */
export const OpensLinks: Story = {
  parameters: INLINE_LINKS,
  args: { source: 'See [the docs](https://example.com/docs).' },
  play: async ({ canvasElement, args }) => {
    const before = window.location.href;
    const anchor = canvasElement.querySelector('a')!;
    await expect(anchor).toHaveAttribute('title', 'https://example.com/docs');
    await userEvent.click(anchor);
    await expect(args['onOpen-link']).toHaveBeenCalledWith('https://example.com/docs');
    // A middle click opens it outside the app too, never in a window of its own.
    anchor.dispatchEvent(
      new MouseEvent('auxclick', { button: 1, bubbles: true, cancelable: true }),
    );
    await expect(args['onOpen-link']).toHaveBeenCalledTimes(2);
    await expect(window.location.href).toBe(before);
  },
};

/** `<script>`, `<img onerror>`, `<iframe>` and inline HTML show as their own characters. */
export const HostileHtml: Story = {
  parameters: INLINE_LINKS,
  args: { source: HOSTILE_HTML },
  play: async ({ canvasElement }) => {
    const text = canvasElement.textContent ?? '';
    await expect(text).toContain('<script>alert(1)</script>');
    await expect(text).toContain('<img src=x onerror="alert(1)">');
    await expect(text).toContain('<b onmouseover="alert(1)">bold</b>');
    await expectInert(canvasElement);
  },
};

/** Dangerous, encoded, mixed-case, relative and protocol-relative links stay text. */
export const HostileLinks: Story = {
  parameters: INLINE_LINKS,
  args: { source: HOSTILE_LINKS },
  play: async ({ canvasElement }) => {
    const anchors = [...canvasElement.querySelectorAll('a')];
    await expect(anchors.map((anchor) => anchor.getAttribute('href'))).toEqual([
      'https://example.com/ok',
    ]);
    await expectInert(canvasElement);
  },
};

/** Images are never loaded: a remote one is a link named by its alt text, a data one is text. */
export const RemoteImage: Story = {
  parameters: INLINE_LINKS,
  args: { source: REMOTE_IMAGE },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain('Image: tracking pixel');
    await expect(canvasElement.textContent).toContain('Image: data image');
    await expectInert(canvasElement);
  },
};

/** Still being written: the open code fence is plain text, not highlighted. */
export const Streaming: Story = {
  args: {
    source: 'Writing the fix:\n\n```rust\nfn main() {\n    println!("hi");',
    streaming: true,
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('pre')?.textContent).toContain('println!');
    await new Promise((resolve) => {
      setTimeout(resolve, 300);
    });
    await expect(canvasElement.querySelector('pre')).not.toHaveAttribute('data-highlighted');
  },
};

/** A language Shiki does not know stays plain, labelled with its name. */
export const UnknownLanguage: Story = {
  args: { source: '```brainfuck\n++++[>++++<-]>.\n```' },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('figcaption')?.textContent).toBe('brainfuck');
    await expect(canvasElement.querySelector('pre')).not.toHaveAttribute('data-highlighted');
  },
};

/** A wide table scrolls inside its own box, which the keyboard can reach. */
export const WideTable: Story = {
  args: {
    source: `| ${Array.from({ length: 12 }, (_, i) => `Column ${i + 1}`).join(' | ')} |\n|${' --- |'.repeat(12)}\n| ${Array.from({ length: 12 }, () => 'value').join(' | ')} |`,
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '360px' } }, [h(Markdown, args)]),
  }),
  play: async ({ canvasElement }) => {
    const box = canvasElement.querySelector<HTMLElement>('.md-table')!;
    await expect(box.scrollWidth).toBeGreaterThan(box.clientWidth);
    await expect(box).toHaveAttribute('tabindex', '0');
  },
};

/** A long code block highlights, but renders token spans only near the lines in view. */
export const LongCode: Story = {
  args: {
    source: [
      '```ts',
      ...Array.from({ length: 1500 }, (_, line) => `const value${line} = ${line};`),
      '```',
    ].join('\n'),
  },
  play: async ({ canvasElement }) => {
    const pre = canvasElement.querySelector<HTMLElement>('pre')!;
    await waitFor(() => expect(pre).toHaveAttribute('data-highlighted', 'true'), {
      timeout: LOAD_MARGIN_MS,
    });
    const spans = () => pre.querySelectorAll('span[style]').length;
    const near = spans();
    await expect(near).toBeGreaterThan(0);
    // Each line has several tokens: a full render would hold thousands of spans.
    await expect(near).toBeLessThan(1500);
    await expect(pre.textContent).toContain('const value1499 = 1499;');

    pre.scrollTop = pre.scrollHeight;
    pre.dispatchEvent(new Event('scroll'));
    await waitFor(() =>
      expect(
        [...pre.querySelectorAll('span')].some((span) => span.textContent === 'value1499'),
      ).toBe(true),
    );
  },
};
