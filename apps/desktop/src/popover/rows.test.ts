import { describe, expect, it } from 'vitest';

import { summary } from '../screens/home/fixtures';
import { toolLabel } from '../screens/home/projects';
import { boardSessions, HOME, permission, question, wait, waiting } from './fixtures';
import {
  answerInText,
  answersOf,
  countLabel,
  needsYouCount,
  type PopoverRow,
  popoverRows,
  quietLine,
} from './rows';

function titles(rows: readonly PopoverRow[]): string[] {
  return rows.map((row) => row.title);
}

describe('popoverRows', () => {
  it('lists every wait, oldest first, so a new ask joins at the bottom', () => {
    const rows = popoverRows(boardSessions());
    expect(titles(rows)).toEqual([
      'Add rate limiting to /login',
      'Checkout page redesign',
      'Bump Terraform providers',
    ]);
    const later = popoverRows([
      ...boardSessions(),
      waiting('new', 'web-app', [wait(permission('Bash', 'ls'), 5)], { title: 'Newest' }),
    ]);
    expect(titles(later).slice(0, 3)).toEqual(titles(rows));
    expect(titles(later).at(-1)).toBe('Newest');
  });

  it('shows the project, launcher and the ask', () => {
    const [first, second] = popoverRows(boardSessions());
    expect(first).toMatchObject({
      kind: 'permission',
      project: 'acme-api',
      launcher: 'Terminal',
      ask: 'Wants to run Bash',
      summary: 'npm run migrate -- --env staging',
      tool: null,
    });
    expect(second).toMatchObject({
      kind: 'question',
      project: 'web-app',
      launcher: 'Claude Desktop',
      question: 'Keep the old coupon field behind a flag, or remove it in this PR?',
      answers: { mode: 'inline', options: ['Keep behind a flag', 'Remove it'] },
    });
  });

  it('gives a session one row per waiting agent, but counts it once, as the menu bar does', () => {
    const sessions = [
      waiting('both', 'acme-api', [
        wait(permission('Bash', 'make'), 300),
        wait(question('Which branch?', ['main', 'dev']), 120, 'agent-1'),
      ]),
    ];
    const rows = popoverRows(sessions);
    expect(rows.map((row) => row.id)).toEqual(['claude-code:both#', 'claude-code:both#agent-1']);
    expect(needsYouCount(sessions)).toBe(1);
  });

  it('never lists a session that does not need you', () => {
    const sessions = [
      summary('idle', { status: 'idle' }),
      summary('working', { status: 'working' }),
      // Stale waits on a session that moved on.
      {
        ...waiting('moved', 'x', [wait(permission('Bash', 'ls'), 60)]),
        status: 'working' as const,
      },
    ];
    expect(popoverRows(sessions)).toEqual([]);
    expect(needsYouCount(sessions)).toBe(0);
  });

  it('takes the oldest wait from an older backend that sends only one', () => {
    const session = waiting('old', 'acme-api', [wait(permission('Read', null), 60)]);
    const rows = popoverRows([{ ...session, attentions: [] }]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ ask: 'Wants to run Read', summary: null });
  });

  it('falls back on the agent’s message, and names an unknown tool generically', () => {
    const rows = popoverRows([
      waiting('m', 'acme-api', [
        wait({ type: 'permission', tool_name: ' ', summary: ' ', message: 'May I?' }, 60),
      ]),
    ]);
    expect(rows[0]).toMatchObject({ ask: 'Wants permission', summary: null, message: 'May I?' });
  });

  it('links each row to its session and names it by project folder', () => {
    const [row] = popoverRows([
      waiting('a/b', 'acme-api', [wait(permission('Bash', 'ls'), 60)], {
        project_dir: `${HOME}/work/acme-api/`,
      }),
    ]);
    expect(row!.href).toBe('#/agents/claude-code/a%2Fb');
    expect(row!.project).toBe('acme-api');
  });
});

describe('answersOf', () => {
  it('shows up to three single-choice options as buttons', () => {
    expect(answersOf(['Yes', 'No'], false)).toEqual({
      mode: 'inline',
      options: ['Yes', 'No'],
      fallback: '2 options · Choose in Nakama',
    });
    expect(answersOf(['A', 'B', 'C'], false).mode).toBe('inline');
  });

  it('sends more options, or several to choose, to Nakama', () => {
    expect(answersOf(['A', 'B', 'C', 'D'], false)).toEqual({
      mode: 'choose',
      label: '4 options · Choose in Nakama',
    });
    expect(answersOf(['A', 'B'], true)).toEqual({
      mode: 'choose',
      label: 'Choose several · Open in Nakama',
    });
  });

  it('has no buttons for a question without options', () => {
    expect(answersOf([], false)).toEqual({ mode: 'none' });
    expect(answersOf([], true)).toEqual({ mode: 'none' });
  });

  it('drops blank options, and keeps the others as the agent wrote them', () => {
    const [row] = popoverRows([
      waiting('q', 'acme-api', [
        wait(
          {
            type: 'question',
            origin: 'ask_user_question',
            question: 'Pick',
            options: [{ label: ' ' }, { label: 'Go' }, { label: 'Commit ' }],
          },
          60,
        ),
      ]),
    ]);
    // Untrimmed: a pick sends its label back, and only an offered label is taken.
    expect(row).toMatchObject({ answers: { mode: 'inline', options: ['Go', 'Commit '] } });
  });
});

describe('tool tags', () => {
  it('tags a session exactly as Home does, and only when it is not Claude Code', () => {
    const tools = [
      { kind: 'claude_code' },
      { kind: 'claude_code_background_job' },
      { kind: 'other_agent', name: 'Cursor' },
      { kind: 'other_agent', name: '  ' },
      { kind: 'unknown', process_name: 'node' },
      { kind: 'unknown' },
      null,
    ] as const;
    const sessions = tools.map((tool, index) =>
      waiting(`s${index}`, 'web-app', [wait(permission('Bash', 'ls'), 600 - index * 10)], { tool }),
    );
    const rows = popoverRows(sessions);
    expect(rows.map((row) => row.tool)).toEqual(sessions.map((session) => toolLabel(session)));
    expect(rows.map((row) => row.tool?.name ?? null)).toEqual([
      null,
      'Background job',
      'Cursor',
      'Unknown tool',
      'Unknown tool',
      'Unknown tool',
      null,
    ]);
  });
});

describe('copy', () => {
  it('says what is working and idle when nothing needs you', () => {
    expect(quietLine([])).toBe('No live sessions');
    expect(
      quietLine([
        summary('a', { status: 'working' }),
        summary('b', { status: 'working', project_dir: '/srv/b', start_cwd: '/srv/b' }),
        summary('c', { status: 'idle' }),
        summary('d', { status: 'ended' }),
      ]),
    ).toBe('2 working · 1 idle, across 2 projects');
    expect(quietLine([summary('c', { status: 'idle' })])).toBe('1 idle, across 1 project');
  });

  it('names the session’s own app in the buttons’ tooltip', () => {
    expect(answerInText('Terminal')).toBe('Answer in the session, in Terminal.');
    expect(answerInText(null)).toBe('Answer in the session.');
  });

  it('reads the count as sessions', () => {
    expect(countLabel(1)).toBe('1 session needs you');
    expect(countLabel(3)).toBe('3 sessions need you');
  });
});
