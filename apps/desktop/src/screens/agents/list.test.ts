import { describe, expect, it } from 'vitest';

import { agoUs, summary } from '../home/fixtures';
import { agentsFixture, allReadFixture } from './fixtures';
import {
  type AgentFilter,
  type AgentRow,
  agentRow,
  agentRows,
  capEnded,
  ENDED_PAGE,
  FILTERS,
  filterCounts,
  holdRows,
  inFilter,
  liveCount,
  liveText,
  moreEndedText,
  moreWaitsLabel,
  moreWaitsText,
  previewOf,
  selectedId,
  shownChips,
} from './list';

/** The preview of the fixture's session `id`. */
function preview(id: string): string {
  return previewOf(agentsFixture().find((session) => session.key.id === id)!);
}

/** A session waiting on a permission `request`, from `agents` (null: the main agent). */
function waiting(
  request: { tool_name: string | null; message?: string | null },
  agents: (string | null)[] = [null],
) {
  return summary('w', {
    status: 'needs_you',
    attentions: agents.map((agent, index) => ({
      request: { type: 'permission' as const, ...request },
      since: agoUs(50 - index),
      agent_id: agent,
      mcp_server: null,
    })),
  });
}

/** `count` ended sessions after one working session, as rows in list order. */
function withEnded(count: number): AgentRow[] {
  return agentRows(
    [
      summary('live', { status: 'working' }),
      ...Array.from({ length: count }, (_, index) =>
        summary(`e${index}`, { status: 'ended', status_since: agoUs(index + 1) }),
      ),
    ],
    'all',
  );
}

const rowIds = (shown: readonly { row: AgentRow }[]) => shown.map((item) => item.row.key.id);

const ids = (filter: Parameters<typeof agentRows>[1]) =>
  agentRows(agentsFixture(), filter).map((row) => row.key.id);

describe('the Agents list', () => {
  it('counts each chip as exactly the rows it shows (PRD 08 AC-5)', () => {
    const sessions = agentsFixture();
    const counts = filterCounts(sessions);
    expect(counts).toEqual({ all: 10, needs_you: 2, working: 3, unread: 1, idle: 3, ended: 1 });
    for (const { id } of FILTERS) {
      expect(agentRows(sessions, id)).toHaveLength(counts[id]);
    }
  });

  it('shows every session under All, Ended ones included, and each other under one chip', () => {
    expect(ids('needs_you')).toEqual(['a-question', 'a-perm']);
    expect(ids('working')).toEqual(['a-work-old', 'b-work', 'a-work-new']);
    // Unread sessions are Idle with a message you have not seen: under Unread, not Idle (FR-2a).
    expect(ids('unread')).toEqual(['o-unread']);
    expect(ids('idle')).toEqual(['n-idle', 'a-idle', 'g-idle']);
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
    expect(ids('ended')).toEqual(['b-ended']);
    expect(inFilter(summary('x', { status: 'ended' }), 'idle')).toBe(false);
    expect(inFilter(summary('x', { status: 'idle', unread: true }), 'idle')).toBe(false);
    expect(inFilter(summary('x', { status: 'idle' }), 'unread')).toBe(false);
  });

  it('puts Unread between Working and Idle (SHL-D2), and Ended after Idle (Q81)', () => {
    expect(FILTERS.map(({ label }) => label)).toEqual([
      'All',
      'Needs you',
      'Working',
      'Unread',
      'Idle',
      'Ended',
    ]);
  });

  it('hides the Unread chip while it has nothing, unless it is the chip in effect', () => {
    const read = allReadFixture();
    const labels = (filter: AgentFilter) =>
      shownChips(filterCounts(read), filter).map(({ label }) => label);
    expect(labels('all')).not.toContain('Unread');
    expect(labels('unread')).toContain('Unread');
    expect(shownChips(filterCounts(agentsFixture()), 'all')).toContainEqual({
      id: 'unread',
      label: 'Unread',
      count: 1,
    });
  });

  it('keeps the Unread chip at zero while the list holds its place', () => {
    const counts = filterCounts(allReadFixture());
    expect(shownChips(counts, 'all', true)).toContainEqual({
      id: 'unread',
      label: 'Unread',
      count: 0,
    });
  });

  it('counts every session under All and exactly one other chip', () => {
    const counts = filterCounts(agentsFixture());
    const { all, ...each } = counts;
    expect(Object.values(each).reduce((sum, count) => sum + count, 0)).toBe(all);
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

  it('tags a sub-agent’s wait, and counts the other waits (Q53)', () => {
    const main = agentRow(waiting({ tool_name: 'Bash' }));
    expect(main).toMatchObject({ subAgent: false, moreWaits: 0 });
    // The oldest wait is the sub-agent's; the main agent waits too.
    const both = agentRow(waiting({ tool_name: 'Bash' }, ['helper', null, 'other']));
    expect(both).toMatchObject({ subAgent: true, moreWaits: 2 });
    expect(moreWaitsText(2)).toBe('+2 more');
    expect(moreWaitsLabel(1)).toBe('1 more wait');
    expect(moreWaitsLabel(2)).toBe('2 more waits');
  });

  it('builds a row once per summary, so unchanged sessions keep their row', () => {
    const session = summary('same', { status: 'idle' });
    expect(agentRow(session)).toBe(agentRow(session));
    expect(agentRow({ ...session })).not.toBe(agentRow(session));
    expect(agentRow({ ...session })).toEqual(agentRow(session));
  });

  it('shows a page of Ended rows at a time, and always the selected one', () => {
    const rows = withEnded(ENDED_PAGE + 30);
    const first = capEnded(rows, ENDED_PAGE, null);
    expect(first.shown).toHaveLength(1 + ENDED_PAGE);
    expect(first.hidden).toBe(30);
    expect(moreEndedText(first.hidden)).toBe('Show 30 more ended');
    expect(moreEndedText(120)).toBe(`Show ${ENDED_PAGE} more ended`);

    expect(capEnded(rows, ENDED_PAGE * 2, null)).toEqual({ shown: rows, hidden: 0 });
    // A link to an ended row past the page shows the rows through it.
    const linked = capEnded(rows, ENDED_PAGE, rows[60]!.id);
    expect(linked.shown.at(-1)).toBe(rows[60]);
    expect(linked.hidden).toBe(rows.length - 61);
    // Live rows always show.
    expect(capEnded(withEnded(0), 0, null).hidden).toBe(0);
    expect(capEnded(withEnded(3), 0, null).shown.map((row) => row.key.id)).toEqual(['live']);
  });

  it('keeps rows in place while held: left rows stay marked, new rows join at the end', () => {
    const [a, b, c, d] = ['a', 'b', 'c', 'd'].map((id) => agentRow(summary(id)));
    const shown = holdRows([], [a!, b!, c!], false);
    expect(rowIds(shown)).toEqual(['a', 'b', 'c']);

    const changedB = agentRow(summary('b', { title: 'New title' }));
    const held = holdRows(shown, [d!, changedB, a!], true, (id) => (id === 'c' ? c : undefined));
    expect(rowIds(held)).toEqual(['a', 'b', 'c', 'd']);
    expect(held.map((item) => item.left)).toEqual([false, false, true, false]);
    // Kept rows show their session as it now is.
    expect(held[1]!.row).toBe(changedB);

    // The hold ends: the live order, without the row that left.
    expect(rowIds(holdRows(held, [d!, changedB, a!], false))).toEqual(['d', 'b', 'a']);
  });

  it('reads the selection from the route', () => {
    expect(selectedId({ source: 'claude-code', id: 'a' })).toBe('claude-code:a');
    expect(selectedId(null)).toBeNull();
  });
});
