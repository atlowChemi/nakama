import type { Attention, AttentionRequest, SessionSummary } from '../bindings';
import { agoUs, folder, HOME, summary } from '../screens/home/fixtures';

/**
 * Hand-written sessions for the popover's tests and stories, made up as the board's sample data
 * is: no real prompts, paths or repository names.
 */

export { agoUs, HOME, NOW_MS } from '../screens/home/fixtures';

/** A wait for `request` that began `seconds` ago, of the main agent or of `agent`. */
export function wait(
  request: AttentionRequest,
  seconds: number,
  agent: string | null = null,
): Attention {
  return { request, since: agoUs(seconds), agent_id: agent, mcp_server: null };
}

export function permission(tool: string, summaryLine: string | null): AttentionRequest {
  return { type: 'permission', tool_name: tool, summary: summaryLine };
}

export function question(
  text: string,
  options: readonly string[] = [],
  multiSelect = false,
): AttentionRequest {
  return {
    type: 'question',
    origin: 'ask_user_question',
    question: text,
    options: options.map((label) => ({ label })),
    multi_select: multiSelect,
  };
}

/** A question that ends the turn (Claude Desktop's `wrap_up`), answered by a message (RPL-5). */
export function endOfTurn(text: string, options: readonly string[]): AttentionRequest {
  return {
    type: 'question',
    origin: 'end_of_turn',
    question: text,
    options: options.map((label) => ({ label })),
    multi_select: false,
  };
}

/** A session whose process runs, as far as Nakama follows it: a message can reach it. */
export const RUNNING: Pick<SessionSummary, 'process'> = {
  process: { pid: 4242, liveness: 'running' },
};

/** A message from another session held for approval in the session (Q86). */
export function heldMessage(): AttentionRequest {
  return { type: 'held_message', message: 'A message from another session needs your approval' };
}

/** A session in project `project` waiting on `waits`, oldest first. */
export function waiting(
  id: string,
  project: string,
  waits: readonly Attention[],
  overrides: Partial<SessionSummary> = {},
): SessionSummary {
  const oldest = waits[0]!;
  return summary(id, {
    ...folder(`${HOME}/work/${project}`),
    status: 'needs_you',
    status_since: oldest.since,
    attention: oldest,
    attentions: [...waits],
    last_event_at: waits.at(-1)!.since,
    ...overrides,
  });
}

/** The board's first popover: three asks, replies not built yet. */
export function boardSessions(): SessionSummary[] {
  return [
    waiting(
      'login',
      'acme-api',
      [wait(permission('Bash', 'npm run migrate -- --env staging'), 12 * 60)],
      { title: 'Add rate limiting to /login', launcher: { kind: 'terminal', name: 'Terminal' } },
    ),
    waiting(
      'checkout',
      'web-app',
      [
        wait(
          question('Keep the old coupon field behind a flag, or remove it in this PR?', [
            'Keep behind a flag',
            'Remove it',
          ]),
          5 * 60,
        ),
      ],
      {
        title: 'Checkout page redesign',
        launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
      },
    ),
    waiting('terraform', 'infra', [wait(permission('Edit', 'modules/network/main.tf'), 60)], {
      title: 'Bump Terraform providers',
      launcher: { kind: 'ide', name: 'VS Code' },
    }),
    summary('working-1', { ...folder(`${HOME}/work/acme-api`), status: 'working' }),
    summary('idle-1', { ...folder(`${HOME}/work/docs-site`), status: 'idle' }),
  ];
}

const LONG_TITLE =
  'Rewrite the getting-started guide for the new CLI flags and the renamed config files';
const LONG_QUESTION =
  'The old guide has three install paths and two of them still use the deprecated config file names. Should the new guide keep a short migration section, link to a separate page, or drop the old names entirely?';
const LONG_COMMAND =
  './gradlew assembleRelease --stacktrace --info -Pandroid.injected.signing.store.file=release.jks';

/** The board's second popover: long text, a tool label, many options and many rows. */
export function manySessions(extra = 8): SessionSummary[] {
  return [
    waiting(
      'guide',
      'docs-site',
      [
        wait(
          question(LONG_QUESTION, [
            'Migration section',
            'Separate page',
            'Drop them',
            'Ask me later',
          ]),
          2 * 3600 + 14 * 60,
        ),
      ],
      { title: LONG_TITLE, launcher: { kind: 'terminal', name: 'iTerm' } },
    ),
    waiting('android', 'mobile-app', [wait(permission('Bash', LONG_COMMAND), 48 * 60)], {
      title: 'Fix the Android release build',
      tool: { kind: 'other_agent', name: 'Cursor' },
      launcher: { kind: 'terminal', name: 'Terminal' },
    }),
    waiting(
      'limits',
      'acme-api',
      [
        wait(
          question(
            'Which endpoints should get the new limiter? Choose any.',
            ['/login', '/signup'],
            true,
          ),
          31 * 60,
        ),
      ],
      { title: 'Per-route rate limits', launcher: { kind: 'terminal', name: 'Terminal' } },
    ),
    ...Array.from({ length: extra }, (_, index) =>
      waiting(
        `more-${index}`,
        'web-app',
        [wait(permission('Bash', `pnpm test --filter package-${index}`), (22 - index) * 60)],
        {
          title: `Upgrade the test runner, part ${index + 1}`,
          launcher: { kind: 'ide', name: 'VS Code' },
        },
      ),
    ),
  ];
}
