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
  if (perm) perm.launcher = { kind: 'claude_desktop', name: 'Claude Desktop' };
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
