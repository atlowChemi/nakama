import { describe, expect, it } from 'vitest';

import { fixture, HOME, summary } from './fixtures';
import {
  displayPath,
  groupProjects,
  NO_DIRECTORY_NAME,
  projectName,
  sessionHref,
  sessionMeta,
  sessionsErrorText,
  sessionTitle,
  summarize,
} from './projects';

const ids = (sessions: readonly { key: { id: string } }[]): string[] =>
  sessions.map((session) => session.key.id);

describe('groupProjects', () => {
  it('groups the fixture by working directory, with names, paths and summaries', () => {
    const projects = groupProjects(fixture(), HOME);

    expect(
      projects.map(({ name, path, summary: line, sessions }) => ({
        name,
        path,
        summary: line,
        sessions: ids(sessions),
      })),
    ).toEqual([
      {
        name: 'alpha',
        path: '~/work/alpha',
        summary: '2 needs you · 2 working · 1 idle',
        sessions: ['a-question', 'a-perm', 'a-work-old', 'a-work-new', 'a-idle'],
      },
      {
        name: 'beta',
        path: '~/work/beta',
        summary: '1 working · 1 ended',
        sessions: ['b-work', 'b-ended'],
      },
      { name: NO_DIRECTORY_NAME, path: null, summary: '1 idle', sessions: ['n-idle'] },
      { name: 'gamma', path: '/srv/gamma', summary: '1 idle', sessions: ['g-idle'] },
    ]);
  });

  it('counts every status in each project', () => {
    const [alpha] = groupProjects(fixture(), HOME);
    expect(alpha?.counts).toEqual({ needs_you: 2, working: 2, idle: 1, ended: 0 });
  });

  it('orders idle and ended rows most recent first', () => {
    const [project] = groupProjects([
      summary('old', { status_since: 100 }),
      summary('ended-new', { status: 'ended', status_since: 400 }),
      summary('new', { status_since: 300 }),
      summary('ended-old', { status: 'ended', status_since: 200 }),
    ]);
    expect(ids(project?.sessions ?? [])).toEqual(['new', 'old', 'ended-new', 'ended-old']);
  });

  it('breaks ties by key, so the order never depends on input order', () => {
    const tied = [summary('b'), summary('a'), summary('c')];
    expect(ids(groupProjects(tied)[0]?.sessions ?? [])).toEqual(['a', 'b', 'c']);
    expect(ids(groupProjects(tied.toReversed())[0]?.sessions ?? [])).toEqual(['a', 'b', 'c']);
  });

  it('shows full paths until the home directory is known', () => {
    const projects = groupProjects(fixture(), null);
    expect(projects.map((project) => project.path)).toEqual([
      `${HOME}/work/alpha`,
      `${HOME}/work/beta`,
      null,
      '/srv/gamma',
    ]);
  });

  it('is empty without sessions', () => {
    expect(groupProjects([])).toEqual([]);
  });
});

describe('projectName and displayPath', () => {
  it('names a project after the last segment of its directory', () => {
    expect(projectName('/Users/dev/work/alpha')).toBe('alpha');
    expect(projectName('/Users/dev/work/alpha/')).toBe('alpha');
    expect(projectName('/')).toBe('/');
    expect(projectName(null)).toBe(NO_DIRECTORY_NAME);
    expect(projectName('  ')).toBe(NO_DIRECTORY_NAME);
  });

  it('writes the home directory as ~, and only a whole segment of it', () => {
    expect(displayPath('/Users/dev/work', '/Users/dev')).toBe('~/work');
    expect(displayPath('/Users/dev', '/Users/dev/')).toBe('~');
    expect(displayPath('/Users/developer/work', '/Users/dev')).toBe('/Users/developer/work');
    expect(displayPath('/srv/gamma', '/Users/dev')).toBe('/srv/gamma');
    expect(displayPath('/srv/gamma', '/')).toBe('/srv/gamma');
  });
});

describe('summarize', () => {
  it('lists the non-zero counts, most urgent first', () => {
    expect(summarize({ needs_you: 1, working: 0, idle: 3, ended: 2 })).toBe(
      '1 needs you · 3 idle · 2 ended',
    );
  });
});

describe('sessionMeta', () => {
  const byId = new Map(fixture().map((session) => [session.key.id, session]));
  const meta = (id: string): string => {
    const session = byId.get(id);
    if (!session) throw new Error(`no session ${id}`);
    return sessionMeta(session);
  };

  it('says what a session waiting on you asks for', () => {
    expect(meta('a-perm')).toBe('permission for Bash');
    expect(meta('a-question')).toBe('asked a question');
    expect(
      sessionMeta(
        summary('p', {
          status: 'needs_you',
          attention: { request: { type: 'permission' }, since: 1 },
        }),
      ),
    ).toBe('asked for permission');
  });

  it('shows the running tool and its summary', () => {
    expect(meta('a-work-old')).toBe('Bash · pnpm test');
    expect(
      sessionMeta(
        summary('t', {
          status: 'working',
          running_tool: { tool_name: 'Read', summary: null, since: 1 },
        }),
      ),
    ).toBe('Read');
  });

  it('falls back to the last event kind when no tool runs', () => {
    expect(meta('a-idle')).toBe('finished turn');
    expect(meta('b-work')).toBe('started a turn');
    expect(sessionMeta(summary('f', { last_event_kind: 'turn.failed' }))).toBe('turn failed');
  });

  it('adds the end reason on an Ended row', () => {
    expect(meta('b-ended')).toBe('ended · logout');
    expect(sessionMeta(summary('e', { status: 'ended', last_event_kind: 'session.ended' }))).toBe(
      'ended',
    );
  });
});

describe('sessionTitle', () => {
  it("uses the agent's title, then the last prompt, then a placeholder", () => {
    expect(sessionTitle(summary('t', { title: 'Fix login' }))).toBe('Fix login');
    expect(sessionTitle(summary('p', { title: ' ', last_prompt_preview: 'Run it' }))).toBe(
      'Run it',
    );
    expect(sessionTitle(summary('u', { title: null }))).toBe('Untitled session');
  });
});

describe('sessionHref', () => {
  it('encodes the key, so an id cannot change the link', () => {
    expect(sessionHref({ source: 'claude-code', id: 'abc' })).toBe('#/agents/claude-code/abc');
    expect(sessionHref({ source: 'claude-code', id: '../x?y#z' })).toBe(
      '#/agents/claude-code/..%2Fx%3Fy%23z',
    );
  });
});

describe('sessionsErrorText', () => {
  it('words each failure', () => {
    expect(sessionsErrorText({ kind: 'unavailable' })).toBe(
      'Nakama could not open its session database.',
    );
    expect(sessionsErrorText({ kind: 'storage', message: 'disk I/O error' })).toBe(
      'Sessions could not be read: disk I/O error',
    );
  });
});
