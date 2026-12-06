import type { SessionSummary } from '../../bindings';

/**
 * Hand-written session summaries for the Home tests. Made up, not taken from real sessions: no
 * real prompts, paths or repository names.
 */

/** The tests' "now": 2026-11-29 12:00:00 UTC, in epoch milliseconds. */
export const NOW_MS = Date.UTC(2026, 10, 29, 12, 0, 0);

/** An instant `seconds` before {@link NOW_MS}, in epoch microseconds as on the wire. */
export function agoUs(seconds: number): number {
  return (NOW_MS - seconds * 1000) * 1000;
}

export const HOME = '/Users/dev';

/**
 * A session's folders, all set to `dir`: its project folder, the working directory it started in
 * and its current one. `null` sets none of them.
 */
export function folder(
  dir: string | null,
): Pick<SessionSummary, 'cwd' | 'project_dir' | 'start_cwd'> {
  return { cwd: dir, project_dir: dir, start_cwd: dir };
}

/** An Idle Claude Code session in `/Users/dev/work/alpha`, changed as given. */
export function summary(id: string, overrides: Partial<SessionSummary> = {}): SessionSummary {
  return {
    key: { source: 'claude-code', id },
    status: 'idle',
    status_since: agoUs(60),
    title: `Session ${id}`,
    ...folder(`${HOME}/work/alpha`),
    project: null,
    tool: { kind: 'claude_code' },
    launcher: null,
    parent: null,
    running_tool: null,
    attention: null,
    attentions: [],
    plan: null,
    plan_at: null,
    permission_mode: null,
    effort: null,
    process: null,
    transcript_path: null,
    subagents: [],
    error: null,
    end_reason: null,
    last_prompt_preview: null,
    last_message_preview: null,
    last_message_at: null,
    unread: false,
    first_event_at: agoUs(3600),
    last_event_at: agoUs(60),
    last_event_kind: 'turn.finished',
    ...overrides,
  };
}

/**
 * Three projects and a session without a directory, in every status:
 * - alpha: a permission wait (4m), a question wait (12m), two working sessions (one ran `cd` into
 *   a subfolder) and an idle one;
 * - beta (written with a trailing slash once): one working, one that ended 30 minutes ago;
 * - /srv/gamma, outside home: one idle, from an older helper (no project folder, then `cd docs`);
 * - no directory: one idle.
 */
export function fixture(): SessionSummary[] {
  const alpha = `${HOME}/work/alpha`;
  const beta = `${HOME}/work/beta`;
  return [
    summary('a-perm', {
      ...folder(alpha),
      status: 'needs_you',
      status_since: agoUs(240),
      title: 'Hook helper',
      attention: {
        request: { type: 'permission', tool_name: 'Bash', summary: 'cargo add serde' },
        since: agoUs(240),
        agent_id: null,
        mcp_server: null,
      },
      attentions: [
        {
          request: { type: 'permission', tool_name: 'Bash', summary: 'cargo add serde' },
          since: agoUs(240),
          agent_id: null,
          mcp_server: null,
        },
      ],
      last_event_kind: 'attention.requested',
    }),
    summary('a-question', {
      ...folder(alpha),
      status: 'needs_you',
      status_since: agoUs(720),
      title: 'Stream review',
      attention: {
        request: { type: 'question', origin: 'ask_user_question', question: 'Which name?' },
        since: agoUs(720),
        agent_id: null,
        mcp_server: null,
      },
      attentions: [
        {
          request: { type: 'question', origin: 'ask_user_question', question: 'Which name?' },
          since: agoUs(720),
          agent_id: null,
          mcp_server: null,
        },
      ],
      last_event_kind: 'attention.requested',
    }),
    summary('a-work-new', {
      ...folder(alpha),
      status: 'working',
      status_since: agoUs(15),
      title: 'Schema tests',
      running_tool: { tool_name: 'Edit', summary: 'src/state.rs', since: agoUs(15) },
      last_event_kind: 'tool.started',
    }),
    summary('a-work-old', {
      ...folder(alpha),
      cwd: `${alpha}/crates/core`,
      status: 'working',
      status_since: agoUs(120),
      title: 'Restore fixes',
      running_tool: { tool_name: 'Bash', summary: 'pnpm test', since: agoUs(40) },
      last_event_kind: 'tool.started',
    }),
    summary('a-idle', { ...folder(alpha), status_since: agoUs(1500), title: 'Vault backup PR' }),
    summary('b-work', {
      ...folder(beta),
      status: 'working',
      status_since: agoUs(30),
      title: 'Socket server',
      last_event_kind: 'turn.started',
    }),
    summary('b-ended', {
      ...folder(`${beta}/`),
      status: 'ended',
      status_since: agoUs(1800),
      title: null,
      last_prompt_preview: 'Fix the flaky test',
      end_reason: 'logout',
      last_event_kind: 'session.ended',
    }),
    summary('g-idle', {
      ...folder('/srv/gamma'),
      project_dir: null,
      cwd: '/srv/gamma/docs',
      status_since: agoUs(10800),
      title: 'Portfolio',
    }),
    summary('n-idle', { ...folder(null), status_since: agoUs(300), title: 'Scratch' }),
  ];
}
