import type { Meta, StoryObj } from '@storybook/vue3-vite';
import { expect, fn, userEvent, waitFor } from 'storybook/test';
import { h, ref } from 'vue';

import Composer from './Composer.vue';

const HELPER =
  'Arrives as a message from another session. It can’t approve permissions; use the cards for those.';

function field(canvas: HTMLElement): HTMLTextAreaElement {
  const found = canvas.querySelector<HTMLTextAreaElement>('[data-test="composer-field"]');
  if (!found) throw new Error('no field');
  return found;
}

function sendButton(canvas: HTMLElement): HTMLButtonElement {
  const found = canvas.querySelector<HTMLButtonElement>('[data-test="composer-send"]');
  if (!found) throw new Error('no send button');
  return found;
}

/**
 * The conversation's composer: a field, a send button and a line on what a message can do. When
 * the session cannot be messaged, a block says why instead. Enter sends; Shift+Enter starts a new
 * line.
 */
const meta = {
  title: 'Components/Conversation/Composer',
  component: Composer,
  args: { modelValue: '', label: 'Message this session', helper: HELPER, onSend: fn() },
  render: (args) => ({
    setup: () => {
      const draft = ref(args.modelValue);
      return () =>
        h('div', { style: { maxWidth: '560px' } }, [
          h(Composer, {
            ...args,
            modelValue: draft.value,
            'onUpdate:modelValue': (value: string) => {
              draft.value = value;
            },
          }),
        ]);
    },
  }),
} satisfies Meta<typeof Composer>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Nothing written yet: the button says it cannot send. */
export const Empty: Story = {
  play: async ({ canvasElement, args }) => {
    await expect(field(canvasElement)).toHaveAccessibleName('Message this session');
    await expect(field(canvasElement)).toHaveAccessibleDescription(HELPER);
    await expect(sendButton(canvasElement)).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(sendButton(canvasElement));
    await expect(args.onSend).not.toHaveBeenCalled();
  },
};

/** Enter sends the draft; Shift+Enter starts a new line instead. */
export const EnterSends: Story = {
  play: async ({ canvasElement, args }) => {
    await userEvent.click(field(canvasElement));
    await userEvent.keyboard('Run the tests{Shift>}{Enter}{/Shift}again');
    await expect(field(canvasElement).value).toBe('Run the tests\nagain');
    await expect(args.onSend).not.toHaveBeenCalled();
    await expect(sendButton(canvasElement)).not.toHaveAttribute('aria-disabled');
    await userEvent.keyboard('{Enter}');
    await expect(args.onSend).toHaveBeenCalledOnce();
    await userEvent.click(sendButton(canvasElement));
    await expect(args.onSend).toHaveBeenCalledTimes(2);
  },
};

/**
 * An input method's confirming Enter does not send: WebKit ends the composition first, and the
 * Enter's keydown then carries key code 229.
 */
export const InputMethodEnter: Story = {
  args: { modelValue: 'にほんご' },
  play: async ({ canvasElement, args }) => {
    const target = field(canvasElement);
    // WebKit's composing Enter carries key code 229.
    const composing = { key: 'Enter', keyCode: 229, bubbles: true, cancelable: true };
    target.dispatchEvent(new KeyboardEvent('keydown', composing));
    target.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true }),
    );
    await expect(args.onSend).not.toHaveBeenCalled();
  },
};

/** A message on its way: the field waits, and the button says so. */
export const Sending: Story = {
  args: { modelValue: 'Run the tests', busy: true },
  play: async ({ canvasElement, args }) => {
    await expect(field(canvasElement)).toHaveAttribute('readonly');
    await expect(sendButton(canvasElement)).toHaveTextContent('Sending…');
    await userEvent.click(sendButton(canvasElement));
    await expect(args.onSend).not.toHaveBeenCalled();
  },
};

/** A line about the next message, read with the field. */
export const WithNote: Story = {
  args: {
    note: 'The session is waiting on a question. Your message arrives after it is answered.',
    status: 'Sent',
  },
  play: async ({ canvasElement }) => {
    await expect(field(canvasElement).getAttribute('aria-describedby')?.split(' ')).toHaveLength(2);
    await expect(canvasElement.querySelector('[data-test="composer-status"]')).toHaveTextContent(
      'Sent',
    );
  },
};

/** The session cannot be messaged: a block with the reason, and no field. */
export const Unavailable: Story = {
  args: { unavailable: { title: 'Messaging unavailable', reason: 'The session’s inbox is gone.' } },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector('[data-test="composer-field"]')).toBeNull();
    await expect(
      canvasElement.querySelector('[data-test="composer-unavailable"]'),
    ).toHaveTextContent('The session’s inbox is gone.');
  },
};

/**
 * The session's inbox goes while the field has focus: the block takes its place and the focus,
 * instead of focus falling to the page.
 */
export const BecomesUnavailable: Story = {
  render: (args) => ({
    setup: () => {
      const unavailable = ref<{ title: string; reason: string } | null>(null);
      const draft = ref('Run the tests');
      return () =>
        h('div', { style: { maxWidth: '560px', display: 'grid', gap: '8px' } }, [
          h(Composer, {
            ...args,
            modelValue: draft.value,
            'onUpdate:modelValue': (value: string) => {
              draft.value = value;
            },
            unavailable: unavailable.value,
          }),
          h(
            'button',
            {
              class: 'btn',
              'data-test': 'lose-inbox',
              // Keeps focus in the field, as the inbox going away would.
              onMousedown: (event: MouseEvent) => {
                event.preventDefault();
              },
              onClick: () => {
                unavailable.value = {
                  title: 'Messaging unavailable',
                  reason: 'The session’s inbox is gone.',
                };
              },
            },
            'Lose the inbox',
          ),
        ]);
    },
  }),
  play: async ({ canvasElement }) => {
    field(canvasElement).focus();
    canvasElement.querySelector<HTMLButtonElement>('[data-test="lose-inbox"]')!.click();
    await waitFor(() =>
      expect(document.activeElement).toBe(
        canvasElement.querySelector('[data-test="composer-unavailable"]'),
      ),
    );
  },
};

/** In a narrow conversation, the helper wraps beside the button. */
export const Narrow: Story = {
  render: (args) => ({
    setup: () => () =>
      h('div', { style: { maxWidth: '300px' } }, [h(Composer, { ...args, modelValue: '' })]),
  }),
  play: async ({ canvasElement }) => {
    const form = canvasElement.querySelector<HTMLElement>('[data-test="composer"]')!;
    await expect(form.scrollWidth).toBeLessThanOrEqual(form.clientWidth + 1);
  },
};
