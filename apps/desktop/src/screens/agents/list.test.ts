import { describe, expect, it } from 'vitest';

import { agoUs, summary } from '../home/fixtures';
import { agentsFixture } from './fixtures';
import {
  agentRow,
  agentRows,
  FILTERS,
  filterCounts,
  inFilter,
  liveCount,
  liveText,
  previewOf,
  selectedId,
} from './list';

/** The preview of the fixture's session `id`. */
function preview(id: string): string {
  return previewOf(agentsFixture().find((session) => session.key.id === id)!);
}

/** A session waiting on a permission `request`. */
function waiting(request: { tool_name: string | null; message?: string | null }) {
  return summary('w', {
    status: 'needs_you',
    attentions: [
      {
        request: { type: 'permission', ...request },
        since: agoUs(5),
        agent_id: null,
        mcp_server: null,
      },
    ],
  });
}

const ids = (filter: Parameters<typeof agentRows>[1]) =>
  agentRows(agentsFixture(), filter).map((row) => row.key.id);

describe('the Agents list', () => {
  it('counts each chip as exactly the rows it shows (PRD 08 AC-5)', () => {
    const sessions = agentsFixture();
    const counts = filterCounts(sessions);
    expect(counts).toEqual({ all: 10, needs_you: 2, working: 3, idle: 4 });
    for (const { id } of FILTERS) {
      expect(agentRows(sessions, id)).toHaveLength(counts[id]);
    }
  });

  it('shows every session under All, Ended ones included, and one status under each chip', () => {
    expect(ids('needs_you')).toEqual(['a-question', 'a-perm']);
    expect(ids('working')).toEqual(['a-work-old', 'b-work', 'a-work-new']);
    // Unread is a kind of Idle: it shows under Idle, first, as on Home.
    expect(ids('idle')).toEqual(['o-unread', 'n-idle', 'a-idle', 'g-idle']);
    expect(ids('all')).toEqual([
      'a-question',
      'a-perm',
      'a-work-old',
      'b-work',
      'a-work-new',
      'o-unread',
      'n-idle',
      'a-idle',
      'g-idle',
      'b-ended',
    ]);
    expect(inFilter(summary('x', { status: 'ended' }), 'idle')).toBe(false);
  });

  it('counts the sessions that have not ended as live', () => {
    expect(liveCount(agentsFixture())).toBe(9);
    expect(liveText(9)).toBe('9 live');
    expect(liveCount([])).toBe(0);
  });

  it('builds a row as Home names the session: title, project, tool and launcher', () => {
    const byId = new Map(agentsFixture().map((session) => [session.key.id, session]));
    const perm = agentRow(byId.get('a-perm')!);
    expect(perm).toMatchObject({
      id: 'claude-code:a-perm',
      title: 'Hook helper',
      display: 'needs_you',
      statusLabel: 'Needs you',
      project: 'alpha',
      tool: null,
      launcher: 'Claude Desktop',
      sinceUs: agoUs(240),
    });

    const unread = agentRow(byId.get('o-unread')!);
    expect(unread).toMatchObject({
      display: 'unread',
      statusLabel: 'Unread',
      project: 'delta',
      tool: { name: 'OpenCode', description: null },
      launcher: 'Ghostty',
      // An Unread row counts from its newest message, as on Home.
      sinceUs: agoUs(840),
    });

    // No title: the latest prompt, as on Home. No folder: the no-directory group's name.
    expect(agentRow(byId.get('b-ended')!).title).toBe('Fix the flaky test');
    expect(agentRow(byId.get('n-idle')!).project).toBe('No project folder');
  });

  it('previews the ask, the running tool, or the last message', () => {
    expect(preview('a-perm')).toBe('Wants to run Bash · cargo add serde');
    expect(preview('a-question')).toBe('Which name?');
    expect(preview('a-work-old')).toBe('Bash · pnpm test');
    expect(preview('a-work-new')).toBe('Edit · src/state.rs');
    expect(preview('o-unread')).toBe('Every story now runs in both themes.');
    // Nothing better known: what it last did, as Home's rows say it.
    expect(preview('b-work')).toBe('started a turn');
    expect(preview('n-idle')).toBe('finished turn');
    expect(preview('b-ended')).toBe('ended · logout');
  });

  it('previews a permission with no summary by its message, and one with neither by the ask', () => {
    expect(previewOf(waiting({ tool_name: 'Write', message: 'Claude wants to write' }))).toBe(
      'Wants to run Write · Claude wants to write',
    );
    expect(previewOf(waiting({ tool_name: null }))).toBe('Wants permission');
  });

  it('does not preview a working session by its last message, which is from an earlier turn', () => {
    const session = summary('w', {
      status: 'working',
      last_message_preview: 'Old answer',
      last_event_kind: 'turn.started',
    });
    expect(previewOf(session)).toBe('started a turn');
  });

  it('reads the selection from the route', () => {
    expect(selectedId({ source: 'claude-code', id: 'a' })).toBe('claude-code:a');
    expect(selectedId(null)).toBeNull();
  });
});
