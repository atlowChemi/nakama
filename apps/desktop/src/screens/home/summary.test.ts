import { describe, expect, it } from 'vitest';

import { agoUs, fixture, folder, NOW_MS, summary } from './fixtures';
import {
  activityLine,
  activityOf,
  dayStartUs,
  endedTodayText,
  homeSummary,
  idleSubline,
  summaryLine,
} from './summary';

/** A working session running `tool_name` with `detail` as its summary; none when tool is null. */
const running = (id: string, tool: string | null, detail: string | null = null) =>
  summary(id, {
    status: 'working',
    running_tool: tool === null ? null : { tool_name: tool, summary: detail, since: agoUs(5) },
  });

const ended = (id: string, at: number) => summary(id, { status: 'ended', status_since: at });

const today = { dayStartUs: dayStartUs(NOW_MS) };

/** An Idle session with a message you have not seen. */
const unread = (id: string) => summary(id, { unread: true, last_message_at: agoUs(30) });

describe('activityOf', () => {
  it.each([
    ['Bash', 'cargo test -p nakama-core', 'running tests'],
    ['Bash', 'pnpm test', 'running tests'],
    ['Bash', 'npm run test:unit', 'running tests'],
    ['Bash', 'go test ./...', 'running tests'],
    ['Bash', 'pnpm exec vitest run', 'running tests'],
    ['Bash', 'python -m pytest -q', 'running tests'],
    ['Bash', 'cd app && cargo nextest run', 'running tests'],
    ['Bash', 'pnpm --silent test', 'running tests'],
    ['Bash', './gradlew test', 'running tests'],
    ['Bash', 'test -f Cargo.toml && echo yes', 'running commands'],
    ['Bash', '[ -d test ] || mkdir test', 'running commands'],
    ['Bash', 'ls test', 'running commands'],
    ['Bash', 'cat tests/fixture.json', 'running commands'],
    ['Bash', 'git commit -m "add test"', 'running commands'],
    ['Bash', 'pnpm -C app test', 'running tests'],
    ['Bash', 'pnpm --filter web test', 'running tests'],
    ['Bash', 'pnpm --filter=web run test:unit', 'running tests'],
    ['Bash', './node_modules/.bin/vitest run', 'running tests'],
    ['Bash', 'npx playwright test', 'running tests'],
    ['Bash', 'uv run pytest -x', 'running tests'],
    ['Bash', 'vitest --run', 'running tests'],
    ['Bash', 'cat vitest.config.ts', 'running commands'],
    ['Bash', 'pnpm add -D vitest', 'running commands'],
    ['Bash', 'pip install pytest', 'running commands'],
    ['Bash', 'rg jest src', 'running commands'],
    ['Bash', 'pnpm --filter web build', 'running commands'],
    ['Bash', 'pnpm build', 'running commands'],
    ['Bash', 'cat contest.txt', 'running commands'],
    ['Bash', 'ls tests_old', 'running commands'],
    ['Bash', null, 'running commands'],
    ['Edit', 'src/state.rs', 'editing'],
    ['Write', 'README.md', 'editing'],
    ['Read', 'src/main.rs', 'reading'],
    ['Grep', 'TODO', 'reading'],
    ['WebSearch', 'vue masonry', 'searching the web'],
    ['Task', 'Explore', 'running subagents'],
    ['mcp__docs__search', null, 'using tools'],
  ])('%s %s → %s', (tool, detail, activity) => {
    expect(activityOf(running('s', tool, detail))).toBe(activity);
  });

  it('is "thinking" while no tool runs', () => {
    expect(activityOf(running('s', null))).toBe('thinking');
  });
});

describe('activityLine', () => {
  it('names the two most common activities with their counts', () => {
    expect(
      activityLine([
        running('a', 'Edit'),
        running('b', 'Bash', 'pnpm test'),
        running('c', 'Bash', 'cargo test'),
        running('d', 'Read'),
        running('e', null),
      ]),
    ).toBe('2 sessions running tests\u00a0· 1 session editing');
  });

  it('breaks ties in a fixed order, not by the order sessions arrive in', () => {
    const sessions = [running('a', null), running('b', 'Read'), running('c', 'Edit')];
    expect(activityLine(sessions)).toBe('1 session editing\u00a0· 1 session reading');
    expect(activityLine(sessions.toReversed())).toBe('1 session editing\u00a0· 1 session reading');
  });

  it('says so when nothing runs', () => {
    expect(activityLine([])).toBe('Nothing running');
  });
});

describe('summaryLine', () => {
  it('reads as on the boards', () => {
    expect(summaryLine(3, 3, 3, 4)).toBe(
      '3 sessions need you · 3 working · 3 idle, across 4 projects',
    );
  });

  it('uses the singular for one', () => {
    expect(summaryLine(1, 1, 0, 1)).toBe('1 session needs you · 1 working, across 1 project');
  });

  it('says nothing needs you, and leaves out other empty statuses', () => {
    expect(summaryLine(0, 2, 0, 1)).toBe('Nothing needs you · 2 working, across 1 project');
    expect(summaryLine(0, 0, 5, 2)).toBe('Nothing needs you · 5 idle, across 2 projects');
  });

  it('says when no session is live', () => {
    expect(summaryLine(0, 0, 0, 0)).toBe('No live sessions');
  });
});

describe('homeSummary', () => {
  it('counts the fixture exactly (PRD 07 AC-1)', () => {
    // Midnight fixed three hours ago, so the result does not depend on the time zone.
    const sinceThreeHours = { dayStartUs: agoUs(3 * 3600) };
    expect(homeSummary(fixture(), sinceThreeHours)).toEqual({
      needsYou: { count: 2, longestSinceUs: agoUs(720) },
      working: { count: 3, activities: ['1 session running tests', '1 session editing'] },
      // b-ended ended 30 minutes ago, after midnight.
      idle: { count: 3, unread: 0, endedToday: 1 },
      // alpha, beta, gamma and the sessions without a project folder.
      projects: 4,
      line: '2 sessions need you · 3 working · 3 idle, across 4 projects',
    });
    // With midnight 15 minutes ago, b-ended ended yesterday.
    expect(homeSummary(fixture(), { dayStartUs: agoUs(900) }).idle.endedToday).toBe(0);
  });

  it('measures the longest wait from the request, else from entering Needs you', () => {
    const sessions = [
      summary('late-request', {
        status: 'needs_you',
        status_since: agoUs(900),
        attention: {
          request: { type: 'question', origin: 'ask_user_question', question: 'Which?' },
          since: agoUs(100),
          agent_id: null,
          mcp_server: null,
        },
      }),
      summary('no-request', { status: 'needs_you', status_since: agoUs(300), attention: null }),
    ];
    expect(homeSummary(sessions, today).needsYou).toEqual({
      count: 2,
      longestSinceUs: agoUs(300),
    });
  });

  it('counts sessions that ended since midnight, and no earlier', () => {
    const start = today.dayStartUs;
    const result = homeSummary(
      [ended('at-midnight', start), ended('just-before', start - 1), ended('now', agoUs(0))],
      today,
    );
    expect(result.idle.endedToday).toBe(2);
    // Ended sessions are not live: they count toward no status and no project.
    expect(result.line).toBe('No live sessions');
    expect(result.projects).toBe(0);
  });

  it('counts a project once however its sessions are spread over it', () => {
    const result = homeSummary(
      [
        summary('a', { ...folder('/srv/one') }),
        summary('b', { ...folder('/srv/one/'), status: 'working' }),
        summary('c', { ...folder('/srv/two'), status: 'ended' }),
      ],
      today,
    );
    expect(result.projects).toBe(1);
  });
});

describe('dayStartUs', () => {
  it('is local midnight of the same day', () => {
    const start = new Date(dayStartUs(NOW_MS) / 1000);
    const now = new Date(NOW_MS);
    expect([start.getHours(), start.getMinutes(), start.getSeconds()]).toEqual([0, 0, 0]);
    expect(start.toDateString()).toBe(now.toDateString());
  });
});

it('writes ended today as on the boards', () => {
  expect(endedTodayText(7)).toBe('7 ended today');
  expect(endedTodayText(1)).toBe('1 ended today');
  expect(endedTodayText(0)).toBe('None ended today');
});

describe('the Idle card with Unread sessions (HOM-5)', () => {
  it('counts Unread sessions in the figure and says how many', () => {
    const sessions = [unread('u1'), unread('u2'), summary('i1'), ended('e1', agoUs(60))];
    const { idle, line } = homeSummary(sessions, today);
    expect(idle).toEqual({ count: 3, unread: 2, endedToday: 1 });
    expect(line).toBe('Nothing needs you · 3 idle, across 1 project');
  });

  it('never counts Unread on a session that is not Idle', () => {
    const working = summary('w', { status: 'working', unread: true });
    expect(homeSummary([working], today).idle.unread).toBe(0);
  });

  it('starts the sub-line with "N unread" when any session is Unread', () => {
    expect(idleSubline({ count: 5, unread: 2, endedToday: 7 })).toEqual({
      unread: '2 unread',
      ended: '7 ended today',
    });
    expect(idleSubline({ count: 2, unread: 2, endedToday: 0 })).toEqual({
      unread: '2 unread',
      ended: 'none ended today',
    });
  });

  it('leaves the sub-line as it was with nothing unread', () => {
    expect(idleSubline({ count: 3, unread: 0, endedToday: 7 })).toEqual({
      unread: null,
      ended: '7 ended today',
    });
    expect(idleSubline({ count: 3, unread: 0, endedToday: 0 }).ended).toBe('None ended today');
  });
});
