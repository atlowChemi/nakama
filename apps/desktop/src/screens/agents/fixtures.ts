import type { SessionSummary } from '../../bindings';
import { agoUs, fixture, folder, HOME, summary } from '../home/fixtures';

/**
 * Made-up sessions for the Agents list's tests and stories: Home's fixture (two waiting, three
 * working, three idle, one ended) plus an Unread session from another tool, launched by Ghostty,
 * and one launched by Claude Desktop. No real prompts, paths or repository names.
 */
export function agentsFixture(): SessionSummary[] {
  const sessions = fixture();
  const perm = sessions.find((session) => session.key.id === 'a-perm');
  if (perm) Object.assign(perm, desktopDetails());
  return [
    ...sessions,
    summary('o-unread', {
      ...folder(`${HOME}/work/delta`),
      key: { source: 'opencode', id: 'o-unread' },
      tool: { kind: 'other_agent', name: 'OpenCode' },
      launcher: { kind: 'terminal', name: 'Ghostty' },
      status_since: agoUs(2400),
      title: 'Tidy the stories',
      unread: true,
      last_message_at: agoUs(840),
      last_message_preview: 'Every story now runs in both themes.',
    }),
  ];
}

/** The PID the fixture's Claude Desktop session runs as. */
export const DESKTOP_PID = 17_013;

/**
 * What the details rail shows for the fixture's Claude Desktop session (Hook helper): its mode and
 * effort, its process, its transcript and a plan two steps in, as on the Agents board.
 */
export function desktopDetails(): Pick<
  SessionSummary,
  'launcher' | 'permission_mode' | 'effort' | 'process' | 'transcript_path' | 'plan'
> {
  return {
    launcher: { kind: 'claude_desktop', name: 'Claude Desktop' },
    permission_mode: 'auto',
    effort: 'high',
    process: { pid: DESKTOP_PID, liveness: 'running' },
    transcript_path: `${HOME}/.claude/projects/alpha/a-perm.jsonl`,
    plan: {
      steps: [
        { content: 'Write the socket server', status: 'completed' },
        { content: 'Check the results of both test runs', status: 'in_progress' },
        { content: 'Wire the helper to the server', status: 'pending' },
        { content: 'Update the docs', status: 'pending' },
      ],
    },
  };
}

/** {@link agentsFixture} with every message seen: nothing is Unread. */
export function allReadFixture(): SessionSummary[] {
  const sessions = agentsFixture();
  for (const session of sessions) session.unread = false;
  return sessions;
}

/** `count` idle sessions, so the list scrolls. */
export function manySessions(count: number): SessionSummary[] {
  return Array.from({ length: count }, (_, index) =>
    summary(`many-${index}`, {
      status_since: agoUs(60 * (index + 1)),
      title: `Session number ${index + 1}`,
      last_message_preview: 'Done.',
    }),
  );
}
