import { AXE_TIMEOUT_MS, axeViolations, rootElement } from '@nakama/ui/test-utils/axe';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { computeAccessibleDescription, computeAccessibleName } from 'dom-accessibility-api';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  type ConnectionStatus,
  events,
  type PendingPermission,
  type SessionSummary,
} from '../bindings';
import { status } from '../screens/connect/fixtures';
import { summary } from '../screens/home/fixtures';
import { liveSessions } from '../test-utils/backend';
import {
  boardSessions,
  endOfTurn,
  NOW_MS,
  permission,
  question,
  RUNNING,
  wait,
  waiting,
} from './fixtures';
import PopoverApp from './PopoverApp.vue';

let wrapper: VueWrapper | null = null;
/** Every command the page sent, with its arguments, in order. */
let calls: { cmd: string; args: unknown }[] = [];
/** The permission requests Nakama holds (RPL-2). */
let pending: PendingPermission[] = [];
/** How the next `answer_question` answers. */
let answerQuestion: () => unknown = () => null;
/** The sessions as the page lists them, moved to the real now. */
let listed: SessionSummary[] = [];
/** When session `id`'s first wait began, as the page lists it. */
const listedSince = (id: string) =>
  listed.find((session) => session.key.id === id)!.attentions[0]!.since;

function mockBackend(
  sessions: SessionSummary[],
  state: ConnectionStatus['state'] = 'connected',
): void {
  // Moved to the real now once, so the held requests' waits move with them.
  listed = liveSessions(sessions, NOW_MS);
  /** `request` held for its wait as the page lists it. */
  const live = (request: PendingPermission): PendingPermission => {
    const at = sessions.findIndex((session) => session.key.id === request.session.id);
    const index = sessions[at]?.attentions.findIndex((each) => each.since === request.wait) ?? -1;
    const since = listed[at]?.attentions[index]?.since;
    return since === undefined ? request : { ...request, wait: since };
  };
  mockIPC(
    (cmd, args) => {
      calls.push({ cmd, args });
      switch (cmd) {
        case 'list_sessions':
          return listed;
        case 'installer_status':
          return status(state);
        case 'list_pending_permissions':
          return { pending: pending.map(live), decided: [] };
        case 'answer_question':
          return answerQuestion();
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

async function render(sessions: SessionSummary[], state?: ConnectionStatus['state']) {
  mockBackend(sessions, state);
  // The real TransitionGroup: its stub would sit between the list and its items.
  wrapper = mount(PopoverApp, {
    attachTo: document.body,
    global: { stubs: { TransitionGroup: false } },
  });
  await flushPromises();
  return wrapper;
}

function sent(cmd: string): unknown[] {
  return calls.filter((call) => call.cmd === cmd).map((call) => call.args);
}

function rows(view: VueWrapper): HTMLElement[] {
  return view.findAll<HTMLElement>('[data-test="popover-row"]').map((row) => row.element);
}

/** The text on screen: without what only assistive technology reads. */
function shown(element: Element): string {
  const copy = element.cloneNode(true);
  if (!(copy instanceof Element)) return '';
  for (const hidden of copy.querySelectorAll('.visually-hidden')) hidden.remove();
  return copy.textContent.replace(/\s+/g, ' ').trim();
}

function key(init: KeyboardEventInit): void {
  (document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }),
  );
}

beforeEach(() => {
  calls = [];
  answerQuestion = () => null;
  pending = [];
});

/**
 * Nakama holds the permission of `session`'s wait: asked once the wait began. (The page moves the
 * sessions to the real now as it lists them, so this is a minute ahead of it, and the mock moves
 * the wait with them.)
 */
function hold(session: SessionSummary, id: string): PendingPermission {
  return {
    id,
    session: session.key,
    agent_id: null,
    tool_name: 'Bash',
    asked: (Date.now() + 60_000) * 1000,
    wait: session.attentions[0]!.since,
  };
}

afterEach(() => {
  wrapper?.unmount();
  wrapper = null;
  clearMocks();
});

describe('the menu bar popover', () => {
  it('lists what needs you, oldest first, with the menu bar’s count', async () => {
    const view = await render(boardSessions());
    expect(rows(view).map((row) => row.querySelector('h2')!.textContent.trim())).toEqual([
      'Add rate limiting to /login',
      'Checkout page redesign',
      'Bump Terraform providers',
    ]);
    const count = view.get('[data-test="popover-panel-count"]');
    expect(count.text()).toContain('3');
    expect(shown(view.get('[data-test="popover-oldest"]').element)).toBe('oldest 12m');
    const first = view.get('[data-test="popover-row"]');
    expect(first.get('[data-test="attention-row-kind"]').text()).toContain('Permission');
    expect(shown(first.get('[data-test="popover-row-time"]').element)).toBe('12m');
    expect(first.get('[data-test="popover-row-project"]').text()).toBe('acme-api');
    expect(first.get('[data-test="popover-row-launcher"]').text()).toContain('Terminal');
    expect(first.get('[data-test="popover-row-ask"]').text()).toBe('Wants to run Bash');
    expect(first.get('[data-test="popover-row-summary"]').text()).toBe(
      'npm run migrate -- --env staging',
    );
  });

  it('shows a question’s options disabled, each pointing to the note and naming the app', async () => {
    const view = await render(boardSessions());
    const note = view.get('[data-test="popover-note"]').element;
    expect(note.textContent).toContain('Some questions can only be answered in their session.');
    const buttons = view.findAll<HTMLButtonElement>('[data-test="popover-row-answer"]');
    expect(buttons.map((button) => button.text())).toEqual(['Keep behind a flag', 'Remove it']);
    for (const button of buttons) {
      expect(button.attributes('aria-disabled')).toBe('true');
      expect(button.attributes('aria-describedby')).toContain(note.id);
    }
    expect(computeAccessibleDescription(buttons[0]!.element)).toContain(
      'Answer in the session, in Claude Desktop.',
    );
    // Pressing one does nothing.
    await buttons[0]!.trigger('click');
    expect(sent('popover_open')).toEqual([]);
  });

  it('sends an end-of-turn question’s option to its live session from its row (RPL-5)', async () => {
    const sessions = [
      waiting(
        'wrap',
        'web-app',
        [wait(endOfTurn('Commit these changes?', ['Commit', 'Not yet']), 60)],
        {
          ...RUNNING,
          launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
        },
      ),
    ];
    const view = await render(sessions);
    // Nothing waits on the note at the top: these options answer from here.
    expect(view.find('[data-test="popover-note"]').exists()).toBe(false);
    const buttons = view.findAll<HTMLButtonElement>('[data-test="popover-row-answer"]');
    expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual([
      undefined,
      undefined,
    ]);
    const note = view.get('[data-test="popover-row-answer-note"]');
    expect(note.text()).toBe('Sends your choice to the session as a message.');
    expect(buttons[1]!.attributes('aria-describedby')).toBe(note.attributes('id'));
    await buttons[1]!.trigger('click');
    await flushPromises();
    expect(sent('answer_question')).toEqual([
      {
        key: { source: 'claude-code', id: 'wrap' },
        since: listedSince('wrap'),
        option: 'Not yet',
      },
    ]);
    expect(view.get('[data-test="popover-row-sent"]').text()).toBe('Sent “Not yet”');
    expect(view.get('[data-test="popover-row-answer-note"]').text()).toBe(
      'Sent “Not yet”. Sent to the session.',
    );
    // The options stay, inert, so focus is not lost.
    expect(
      view
        .findAll('[data-test="popover-row-answer"]')
        .map((button) => button.attributes('aria-disabled')),
    ).toEqual(['true', 'true']);
  });

  it('sends an option as the agent wrote it, spaces included (RPL-5)', async () => {
    const view = await render([
      waiting(
        'wrap',
        'web-app',
        [wait(endOfTurn('Commit these changes?', ['Commit ', 'Not yet']), 60)],
        RUNNING,
      ),
    ]);
    const [button] = view.findAll('[data-test="popover-row-answer"]');
    await button!.trigger('click');
    await flushPromises();
    // The backend takes only a label the question offers, exactly.
    expect(sent('answer_question')).toEqual([
      {
        key: { source: 'claude-code', id: 'wrap' },
        since: listedSince('wrap'),
        option: 'Commit ',
      },
    ]);
  });

  it('answers an end-of-turn question only in a session Nakama knows runs (RPL-5)', async () => {
    const view = await render([
      waiting('wrap', 'web-app', [wait(endOfTurn('Commit these changes?', ['Commit']), 60)]),
    ]);
    const [button] = view.findAll('[data-test="popover-row-answer"]');
    expect(button!.attributes('aria-disabled')).toBe('true');
    await button!.trigger('click');
    expect(sent('answer_question')).toEqual([]);
  });

  it('answers a permission Nakama holds from its row (RPL-2)', async () => {
    const [login, , terraform] = boardSessions();
    pending = [hold(login!, 'attention-login')];
    const view = await render(boardSessions());
    const [first, , last] = rows(view);
    // Held: Allow once and Deny, and the session asks too (no remaining time, Q82).
    const decisions = first!.querySelectorAll<HTMLButtonElement>(
      '[data-test="popover-row-decision"]',
    );
    expect([...decisions].map((button) => button.textContent.trim())).toEqual([
      'Allow once',
      'Deny',
    ]);
    expect(computeAccessibleDescription(decisions[0]!)).toBe('Also asking in the session');
    // Not held: answered in the session only.
    expect(last!.querySelector('[data-test="popover-row-decision"]')).toBeNull();
    expect(last!.querySelector('[data-test="popover-row-reply-note"]')!.textContent).toBe(
      'Answer in VS Code. Nakama is not holding this request.',
    );
    expect(terraform).toBeDefined();

    decisions[1]!.click();
    await flushPromises();
    expect(sent('decide_permission')).toEqual([
      { id: 'attention-login', wait: listedSince(login!.key.id), choice: 'deny' },
    ]);
    expect(sent('popover_open')).toEqual([]);
    expect(first!.querySelector('[data-test="popover-row-decided"]')!.textContent).toBe('Denied');
    // The buttons stay, inert, so focus is not lost.
    expect(
      [...first!.querySelectorAll('[data-test="popover-row-decision"]')].map((button) =>
        button.getAttribute('aria-disabled'),
      ),
    ).toEqual(['true', 'true']);
  });

  it('answers Claude Code’s own question Nakama holds with the label as the agent wrote it (Q84)', async () => {
    const sessions = [
      waiting('q', 'acme-api', [wait(question('Ship?', [' Ship it ', 'Hold']), 60)], RUNNING),
    ];
    pending = [{ ...hold(sessions[0]!, 'attention-q'), tool_name: 'AskUserQuestion' }];
    const view = await render(sessions);
    const buttons = view.findAll<HTMLButtonElement>('[data-test="popover-row-answer"]');
    expect(buttons.map((button) => button.attributes('aria-disabled'))).toEqual([
      undefined,
      undefined,
    ]);
    await buttons[0]!.trigger('click');
    await flushPromises();
    // Untrimmed: the backend takes only a label the question offered.
    expect(sent('answer_held_question')).toEqual([
      { id: 'attention-q', wait: listedSince('q'), option: ' Ship it ' },
    ]);
    expect(sent('answer_question')).toEqual([]);
  });

  it('opens a row’s session in the window from its title, Open, the row itself, or Return', async () => {
    const view = await render(boardSessions());
    const session = { kind: 'session', session: { source: 'claude-code', id: 'login' } };
    await view.get('[data-test="attention-row-title"]').trigger('click');
    await view.get('[data-test="attention-row-open"]').trigger('click');
    // Anywhere on the row but a button.
    await view.get('[data-test="popover-row-ask"]').trigger('click');
    await view.get('[data-test="popover-row-answer"]').trigger('click');
    rows(view)[0]!.focus();
    key({ key: 'Enter' });
    await flushPromises();
    expect(sent('popover_open')).toEqual([
      { destination: session },
      { destination: session },
      { destination: session },
      { destination: session },
    ]);
    // A focused row is read by its title.
    expect(computeAccessibleName(rows(view)[0]!)).toBe('Add rate limiting to /login');
    const open = view.get('[data-test="attention-row-open"]').element;
    expect(computeAccessibleName(open)).toBe('Open Add rate limiting to /login in Nakama');
  });

  it('sends a question with many options to Nakama with one button', async () => {
    const view = await render([
      waiting('q', 'acme-api', [wait(question('Which?', ['A', 'B', 'C', 'D']), 60)]),
    ]);
    expect(view.find('[data-test="popover-row-answer"]').exists()).toBe(false);
    const choose = view.get('[data-test="popover-row-choose"]');
    expect(choose.text()).toBe('4 options · Choose in Nakama');
    await choose.trigger('click');
    expect(sent('popover_open')).toEqual([
      { destination: { kind: 'session', session: { source: 'claude-code', id: 'q' } } },
    ]);
  });

  it('starts on the first row when shown, and moves between rows with the arrows', async () => {
    const view = await render(boardSessions());
    await events.popoverShown.emit();
    await flushPromises();
    expect(document.activeElement).toBe(rows(view)[0]);
    key({ key: 'ArrowDown' });
    expect(document.activeElement).toBe(rows(view)[1]);
    key({ key: 'ArrowDown' });
    key({ key: 'ArrowDown' });
    expect(document.activeElement).toBe(rows(view)[2]);
    key({ key: 'ArrowUp' });
    expect(document.activeElement).toBe(rows(view)[1]);
    // Only that row and its controls are in the tab order.
    const stops = view
      .findAll<HTMLElement>('[data-test="popover-rows"] [tabindex="0"]')
      .map((element) => element.element);
    expect(stops.every((element) => rows(view)[1]!.contains(element))).toBe(true);
  });

  it('closes on Esc and opens Nakama on ⌘O', async () => {
    await render(boardSessions());
    key({ key: 'Escape' });
    key({ key: 'o', metaKey: true });
    await flushPromises();
    expect(sent('popover_close')).toHaveLength(1);
    expect(sent('popover_open')).toEqual([{ destination: null }]);
  });

  it('opens Nakama and quits from its footer', async () => {
    const view = await render(boardSessions());
    await view.get('[data-test="popover-open-app"]').trigger('click');
    await view.get('[data-test="popover-quit"]').trigger('click');
    expect(sent('popover_open')).toEqual([{ destination: null }]);
    expect(sent('popover_quit')).toHaveLength(1);
  });

  it('follows the sessions live: a new ask joins at the bottom, an answered one goes', async () => {
    const sessions = boardSessions();
    const view = await render(sessions);
    const [login, checkout] = liveSessions(sessions, NOW_MS);
    const added = liveSessions(
      [waiting('new', 'web-app', [wait(permission('Bash', 'ls'), 2)], { title: 'Newest ask' })],
      NOW_MS,
    );
    await events.sessionsChanged.emit({ sessions: added, hidden: [] });
    await flushPromises();
    expect(rows(view).at(-1)!.textContent).toContain('Newest ask');
    expect(view.get('[data-test="popover-panel-count"]').text()).toContain('4');

    await events.sessionsChanged.emit({
      sessions: [
        {
          ...login!,
          status: 'working',
          attention: null,
          attentions: [],
          last_event_at: login!.last_event_at + 1,
        },
      ],
      hidden: [],
    });
    // It collapses out (a leave transition), then the next row is first.
    await vi.waitFor(() => {
      expect(rows(view)[0]!.textContent).toContain(checkout!.title!);
    });
    expect(rows(view)).toHaveLength(3);
  });

  it('says so when nothing needs you, with what is working and idle', async () => {
    const view = await render([
      summary('w', { status: 'working' }),
      summary('i', { status: 'idle' }),
    ]);
    const empty = view.get('[data-test="popover-empty"]');
    expect(empty.text()).toContain('None of your nakama need you');
    expect(empty.text()).toContain('1 working · 1 idle, across 1 project');
    expect(view.find('[data-test="popover-panel-count"]').exists()).toBe(false);
    expect(view.find('[data-test="popover-note"]').exists()).toBe(false);
  });

  it('points to Connect when no agent is connected', async () => {
    const view = await render([], 'not_connected');
    const empty = view.get('[data-test="popover-not-connected"]');
    expect(empty.text()).toContain('Nakama is not connected yet');
    await view.get('[data-test="popover-connect"]').trigger('click');
    expect(sent('popover_open')).toEqual([{ destination: { kind: 'connect' } }]);
  });

  it('starts on the first button when nothing is listed', async () => {
    const view = await render([], 'not_connected');
    await events.popoverShown.emit();
    await flushPromises();
    expect(document.activeElement).toBe(view.get('[data-test="popover-connect"]').element);
  });

  it(
    'has no accessibility violations',
    async () => {
      const view = await render(boardSessions());
      expect(await axeViolations(rootElement(view))).toEqual([]);
    },
    AXE_TIMEOUT_MS,
  );
});
