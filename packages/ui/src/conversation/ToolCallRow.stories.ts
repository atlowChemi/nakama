import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, userEvent, waitFor } from 'storybook/test';
import { h, ref } from 'vue';

import { HIGHLIGHT_MARGIN_MS } from '../test-utils/layout';
import ToolCallRow from './ToolCallRow.vue';

const OUTPUT = Array.from({ length: 40 }, (_, line) => `test case_${line + 1} ... ok`).join('\n');

function toggle(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('button[aria-expanded]');
  if (!found) throw new Error('no toggle');
  return found;
}

/**
 * A tool call collapsed to one line (tool, what it acts on, duration) that expands to its output
 * (PRD 08 FR-5). A long command is cut with an ellipsis on the line and shown whole when expanded.
 */
const meta = {
  title: 'Components/Conversation/ToolCallRow',
  component: ToolCallRow,
  args: {
    name: 'Bash',
    detail: 'cargo test -p nakama-core',
    state: 'succeeded',
    duration: '4.2 s',
    output: 'test result: ok. 601 passed; 0 failed',
    expanded: false,
  },
  render: (args) => ({
    setup() {
      const expanded = ref(args.expanded);
      return () =>
        h('div', { style: { maxWidth: '560px' } }, [
          h(ToolCallRow, {
            ...args,
            expanded: expanded.value,
            'onUpdate:expanded': (value: boolean) => {
              expanded.value = value;
            },
          }),
        ]);
    },
  }),
} satisfies Meta<typeof ToolCallRow>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Succeeded, collapsed: one line. */
export const Collapsed: Story = {
  play: async ({ canvasElement }) => {
    const button = toggle(canvasElement);
    await expect(button.getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
    await expect(button.textContent).toContain('cargo test');
    await expect(canvasElement.textContent).not.toContain('601 passed');
  },
};

/** Expanded by keyboard to its output, and closed again. */
export const Keyboard: Story = {
  play: async ({ canvasElement }) => {
    await userEvent.tab();
    await userEvent.keyboard('{Enter}');
    await expect(canvasElement.textContent).toContain('601 passed');
    await userEvent.keyboard('{Enter}');
    await expect(canvasElement.textContent).not.toContain('601 passed');
  },
};

/** Still running: says so, and has no output yet. */
export const Running: Story = {
  args: { state: 'running', duration: null, output: null, expanded: true },
  play: async ({ canvasElement }) => {
    await expect(toggle(canvasElement).textContent).toContain('Running');
    await expect(canvasElement.textContent).toContain('No output yet.');
  },
};

/** Failed, with its error. */
export const Failed: Story = {
  args: { state: 'failed', output: 'error[E0425]: cannot find value `x`', expanded: true },
};

/** Denied from Nakama: who denied it shows on the collapsed line, in place of "Denied". */
export const Denied: Story = {
  args: {
    name: 'Write',
    detail: '/work/project/src/main.rs',
    state: 'denied',
    duration: null,
    decision: 'Denied from Nakama',
    decisionDenies: true,
    output: 'Permission to use Write has been denied.',
    expanded: false,
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('.tool-call-state')).toBeNull();
    await expect(canvasElement.querySelector('.tool-call-decision')?.textContent).toBe(
      'Denied from Nakama',
    );
  },
};

/** Allowed from Nakama, then denied elsewhere: "Denied" still shows, with who allowed it after it. */
export const AllowedThenDenied: Story = {
  args: {
    state: 'denied',
    decision: 'Allowed from Nakama',
    output: 'Permission to use Bash has been denied.',
  },
  play: async ({ canvasElement }) => {
    const line = toggle(canvasElement).textContent ?? '';
    await expect(line).toContain('Denied');
    await expect(line).toContain('Allowed from Nakama');
    await expect(line.indexOf('Denied')).toBeLessThan(line.indexOf('Allowed from Nakama'));
  },
};

/** Allowed from Nakama, then failed: the state still shows, with who allowed it after it. */
export const AllowedThenFailed: Story = {
  args: {
    state: 'failed',
    decision: 'Allowed from Nakama',
    output: 'error: could not compile `nakama-core`',
  },
  play: async ({ canvasElement }) => {
    const line = toggle(canvasElement).textContent ?? '';
    await expect(line).toContain('Failed');
    await expect(line).toContain('Allowed from Nakama');
    await expect(line.indexOf('Failed')).toBeLessThan(line.indexOf('Allowed from Nakama'));
  },
};

/** Allowed from Nakama and still running: it says so. */
export const AllowedRunning: Story = {
  args: { state: 'running', decision: 'Allowed from Nakama', duration: null, output: null },
  play: async ({ canvasElement }) => {
    const line = toggle(canvasElement).textContent ?? '';
    await expect(line).toContain('Running');
    await expect(line).toContain('Allowed from Nakama');
  },
};

/** A short detail that fits its line is not repeated in the body. */
export const ShortDetail: Story = {
  args: { detail: 'ls', expanded: true },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('.tool-call-full')).toBeNull();
  },
};

/** A long command on a narrow line: cut on the line, whole in the body. */
export const LongCommand: Story = {
  args: {
    detail: `rg --files-with-matches --hidden --glob '!target' ${'very-long-pattern-'.repeat(8)}`,
    expanded: true,
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '360px' } }, [h(ToolCallRow, args)]),
  }),
  play: async ({ canvasElement }) => {
    const line = canvasElement.querySelector<HTMLElement>('.tool-call-detail');
    await expect(line!.scrollWidth).toBeGreaterThan(line!.clientWidth);
    await waitFor(() =>
      expect(canvasElement.querySelector('.tool-call-full')?.textContent).toContain(
        'very-long-pattern-very-long-pattern-',
      ),
    );
  },
};

/** Long output scrolls inside the row, and is cut short where the reader stopped. */
export const LongOutput: Story = {
  args: { output: OUTPUT, truncated: true, expanded: true },
  play: async ({ canvasElement }) => {
    const pre = canvasElement.querySelector('pre');
    await expect(pre!.scrollHeight).toBeGreaterThan(pre!.clientHeight);
    await expect(canvasElement.textContent).toContain('The output is cut short here.');
  },
};

/**
 * The highlighted token spans: each coloured through a `--shiki-*` variable. How many lines get
 * more than one token depends on Shiki's time budget per line, which a slow, cold machine can use
 * up, so the stories check that highlighting ran rather than how it split the line.
 */
function colouredTokens(element: Element | null): HTMLElement[] {
  return [...(element?.querySelectorAll<HTMLElement>('span[style]') ?? [])].filter((span) =>
    span.style.color.includes('--shiki-'),
  );
}

/**
 * A Bash command highlighted (CNV-7), on the line and in full when it is cut: keywords, strings and
 * flags in the code colours, plain words in the line's quiet colour. The output stays plain.
 */
export const HighlightedCommand: Story = {
  args: {
    lang: 'bash',
    detail: `for crate in core schema; do cargo test -p "nakama-$crate" --locked 2>&1 | tee "log/$crate.txt"; done`,
    output: 'test result: ok. 601 passed; 0 failed',
    expanded: true,
  },
  render: (args) => ({
    setup: () => () => h('div', { style: { maxWidth: '420px' } }, [h(ToolCallRow, args)]),
  }),
  play: async ({ canvasElement }) => {
    const line = canvasElement.querySelector('.tool-call-detail');
    await waitFor(() => expect(line).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    await expect(colouredTokens(line).length).toBeGreaterThan(0);
    // The text is the command, as given, highlighted or not.
    await expect(line?.textContent).toBe(
      `for crate in core schema; do cargo test -p "nakama-$crate" --locked 2>&1 | tee "log/$crate.txt"; done`,
    );
    const full = canvasElement.querySelector('.tool-call-full');
    await expect(colouredTokens(full).length).toBeGreaterThan(0);
    await expect(canvasElement.querySelector('.tool-call-output span')).toBeNull();
  },
};

/** A path is not code: an Edit's file stays plain, with no language. */
export const PlainPath: Story = {
  args: { name: 'Edit', detail: 'crates/nakama-core/src/lib.rs', output: null },
  play: async ({ canvasElement }) => {
    const line = canvasElement.querySelector('.tool-call-detail');
    await expect(line).not.toHaveAttribute('data-highlighted');
    await expect(line?.querySelector('span')).toBeNull();
  },
};

const MESSAGE_INPUT = JSON.stringify(
  {
    to: 'reviewer',
    summary: 'Parser fix ready',
    message: 'The CRLF fix is pushed; 3 tests added, all green.',
    attach: ['src/parser.ts', 'src/parser.test.ts'],
    urgent: false,
  },
  null,
  2,
);
const MESSAGE_OUTPUT =
  '{"success":true,"id":12345678901234567890,"delivered_to":"reviewer","ratio":1.0,"at":null}';
/** The output laid out: indented, with every value as written (the big id, `1.0`). */
const MESSAGE_LAID_OUT =
  '{\n  "success": true,\n  "id": 12345678901234567890,\n  "delivered_to": "reviewer",\n  "ratio": 1.0,\n  "at": null\n}';

/** A tool that is not a command, with JSON in and out: collapsed, its line names only the tool. */
export const JsonCollapsed: Story = {
  args: { name: 'SendMessage', detail: null, input: MESSAGE_INPUT, output: MESSAGE_OUTPUT },
  play: async ({ canvasElement }) => {
    await expect(toggle(canvasElement).textContent).toContain('SendMessage');
    await expect(canvasElement.querySelector('[data-test="tool-call-input"]')).toBeNull();
    await expect(canvasElement.textContent).not.toContain('delivered_to');
  },
};

/** Expanded: the input, pretty-printed and highlighted as JSON, above the output. */
export const JsonInput: Story = {
  args: { ...JsonCollapsed.args, output: 'Message sent to reviewer.', expanded: true },
  play: async ({ canvasElement }) => {
    const input = canvasElement.querySelector('[data-test="tool-call-input"]');
    await waitFor(() => expect(input).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    await expect(colouredTokens(input).length).toBeGreaterThan(0);
    await expect(input?.textContent).toBe(MESSAGE_INPUT);
    const labels = [...canvasElement.querySelectorAll('.tool-call-label')];
    await expect(labels.map((label) => label.textContent)).toEqual(['Input', 'Output']);
  },
};

/** A result that is a JSON object: indented and highlighted, its values exactly as written. */
export const JsonOutput: Story = {
  args: { ...JsonCollapsed.args, expanded: true },
  play: async ({ canvasElement }) => {
    const output = canvasElement.querySelector('[data-test="tool-call-output"]');
    await expect(output).toHaveAttribute('data-json', 'true');
    await waitFor(() => expect(output).toHaveAttribute('data-highlighted', 'true'), {
      timeout: HIGHLIGHT_MARGIN_MS,
    });
    await expect(colouredTokens(output).length).toBeGreaterThan(0);
    await expect(output?.textContent).toBe(MESSAGE_LAID_OUT);
    await expect(output).toHaveAccessibleName('Output');
    await expect(canvasElement.querySelector('[data-test="tool-call-input"]')).toHaveAccessibleName(
      'Input',
    );
  },
};

/** A result in words stays as it came, plain, under the highlighted input. */
export const NonJsonOutput: Story = {
  args: {
    ...JsonCollapsed.args,
    output: 'Message queued for reviewer: {"id": 7} (they are busy)',
    expanded: true,
  },
  play: async ({ canvasElement }) => {
    const output = canvasElement.querySelector('[data-test="tool-call-output"]');
    await expect(output).not.toHaveAttribute('data-json');
    await expect(output?.textContent).toBe(
      'Message queued for reviewer: {"id": 7} (they are busy)',
    );
    await expect(output?.querySelector('span')).toBeNull();
  },
};

/** JSON over the 20,000-character cap stays as it came: neither pretty-printed nor highlighted. */
export const LargeJsonOutput: Story = {
  args: {
    name: 'mcp__notes__list',
    detail: null,
    input: JSON.stringify({ folder: 'drafts', limit: 500 }, null, 2),
    output: JSON.stringify(
      Array.from({ length: 400 }, (_, index) => ({
        id: index + 1,
        title: `Draft note ${index + 1}`,
        tags: ['draft', 'notes'],
      })),
    ),
    expanded: true,
  },
  play: async ({ canvasElement, args }) => {
    await expect(args.output!.length).toBeGreaterThan(20_000);
    const output = canvasElement.querySelector('[data-test="tool-call-output"]');
    await expect(output).not.toHaveAttribute('data-json');
    await expect(output?.textContent).toBe(args.output);
    await expect(output?.querySelector('span')).toBeNull();
    await expect(output).toHaveAccessibleName('Output');
    await expect(output!.scrollHeight).toBeGreaterThan(output!.clientHeight);
  },
};

/** An input whose long values were cut says so under it. */
export const JsonInputCut: Story = {
  args: { ...JsonInput.args, inputTruncated: true },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain('Long values in the input are cut short.');
  },
};
