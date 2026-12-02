import { describe, expect, it } from 'vitest';

import type { SessionStatus, SessionSummary, Source } from '../../bindings';
import { agoUs, fixture, folder, HOME, summary } from './fixtures';
import {
  displayPath,
  emptyState,
  ENDED_ON_HOME_US,
  groupProjects,
  hasLeftHome,
  hiddenEndedText,
  leftHomeHorizon,
  MAX_ENDED_ROWS,
  NO_DIRECTORY_NAME,
  pinLabel,
  projectFolder,
  projectKey,
  projectPath,
  projectName,
  rowStatus,
  type SessionNode,
  sessionHref,
  sessionMeta,
  sessionsErrorText,
  sessionTitle,
  startedFromText,
  summarize,
  toolLabel,
  UNKNOWN_TOOL,
  worktreeLabel,
} from './projects';

const ids = (sessions: readonly { key: { id: string } }[]): string[] =>
  sessions.map((session) => session.key.id);

/** A session in `/w/one` or `/w/two`, for the card-order test. */
const one = (status: SessionStatus, since: number): SessionSummary =>
  summary('one', { ...folder('/w/one'), status, status_since: since });
const two = (status: SessionStatus, since: number): SessionSummary =>
  summary('two', {
    ...folder('/w/two'),
    status,
    status_since: since,
    attention:
      status === 'needs_you'
        ? {
            request: { type: 'permission', tool_name: 'Bash' },
            since,
            agent_id: null,
            mcp_server: null,
          }
        : null,
  });

describe('groupProjects', () => {
  it('groups the fixture by working directory, with names, paths and summaries', () => {
    const projects = groupProjects(fixture(), { home: HOME });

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
      { name: 'gamma', path: '/srv/gamma', summary: '1 idle', sessions: ['g-idle'] },
      { name: NO_DIRECTORY_NAME, path: null, summary: '1 idle', sessions: ['n-idle'] },
    ]);
  });

  it('counts every status in each project', () => {
    const [alpha] = groupProjects(fixture(), { home: HOME });
    expect(alpha?.counts).toEqual({ needs_you: 2, working: 2, unread: 0, idle: 1, ended: 0 });
  });

  it('keeps a session that changes folder in its card, whatever order cards are in', () => {
    // A session in ~/repos/app runs `cd apps/desktop`, then goes somewhere else entirely.
    const app = `${HOME}/repos/app`;
    const others = [
      summary('a', folder(`${HOME}/repos/api`)),
      summary('z', folder(`${HOME}/repos/zeta`)),
    ];
    const at = (cwd: string) =>
      groupProjects([...others, summary('s', { ...folder(app), cwd, status: 'working' })], {
        home: HOME,
      }).map(({ name, path, sessions }) => ({ name, path, sessions: ids(sessions) }));

    const before = at(app);
    expect(before).toEqual([
      { name: 'api', path: '~/repos/api', sessions: ['a'] },
      { name: 'app', path: '~/repos/app', sessions: ['s'] },
      { name: 'zeta', path: '~/repos/zeta', sessions: ['z'] },
    ]);
    // No "desktop" card appears, and the cards keep their alphabetical order.
    expect(at(`${app}/apps/desktop`)).toEqual(before);
    expect(at('/somewhere/else')).toEqual(before);
  });

  it('groups by the project folder, else the folder the session started in, never the current one', () => {
    expect(
      projectFolder(summary('p', { project_dir: '/w/app/', start_cwd: '/w/app/src', cwd: '/w/x' })),
    ).toBe('/w/app');
    // An older helper or another agent: no project folder.
    expect(
      projectFolder(summary('s', { project_dir: null, start_cwd: '/w/app', cwd: '/w/app/src' })),
    ).toBe('/w/app');
    expect(
      projectFolder(summary('b', { project_dir: ' ', start_cwd: '/w/app', cwd: '/w/x' })),
    ).toBe('/w/app');
    expect(
      projectFolder(summary('n', { project_dir: null, start_cwd: null, cwd: '/w/x' })),
    ).toBeNull();

    const projects = groupProjects(
      [
        summary('new', { project_dir: '/w/app', start_cwd: '/w/app', cwd: '/w/app/apps/desktop' }),
        summary('old', { project_dir: null, start_cwd: '/w/app', cwd: '/w/app/docs' }),
        summary('none', { project_dir: null, start_cwd: null, cwd: '/w/app/docs' }),
      ],
      { home: HOME },
    );
    expect(projects.map(({ id, sessions }) => ({ id, sessions: ids(sessions) }))).toEqual([
      { id: '/w/app', sessions: ['new', 'old'] },
      { id: '', sessions: ['none'] },
    ]);
  });

  it("groups a repository's worktrees in one card, still alphabetical by repository", () => {
    // `~/repos` is a symlink to `/Volumes/data/repos`: the backend's key resolves it, and git
    // names the sibling worktree's main worktree by its physical path.
    const app = `${HOME}/repos/app`;
    const key = '/Volumes/data/repos/app';
    const inWorktree = (id: string, dir: string, branch: string | null): SessionSummary =>
      summary(id, {
        ...folder(dir),
        project: {
          key,
          path: key,
          worktree: { name: dir.slice(dir.lastIndexOf('/') + 1), branch },
        },
      });
    const projects = groupProjects(
      [
        summary('zeta', folder(`${HOME}/repos/zeta`)),
        inWorktree('sibling', `${HOME}/repos/app-feature`, 'feature'),
        inWorktree('claude', `${app}/.claude/worktrees/x`, null),
        summary('main', {
          ...folder(app),
          project: { key, path: app, worktree: null },
          status_since: 1,
        }),
        summary('alpha', folder(`${HOME}/repos/alpha`)),
      ],
      { home: HOME },
    );
    expect(
      projects.map(({ name, path, sessions }) => ({ name, path, sessions: ids(sessions) })),
    ).toEqual([
      { name: 'alpha', path: '~/repos/alpha', sessions: ['alpha'] },
      { name: 'app', path: '~/repos/app', sessions: ['claude', 'sibling', 'main'] },
      { name: 'zeta', path: '~/repos/zeta', sessions: ['zeta'] },
    ]);
  });

  it('groups by the folder until the backend resolves it, then by its key', () => {
    const app = `${HOME}/repos/app`;
    const unresolved = summary('new', folder(`${HOME}/repos/app-feature`));
    expect(projectKey(unresolved)).toBe(`${HOME}/repos/app-feature`);
    expect(projectPath(unresolved)).toBe(`${HOME}/repos/app-feature`);
    const resolved = {
      ...unresolved,
      project: { key: app, path: app, worktree: { name: 'app-feature', branch: 'feature' } },
    };
    expect(projectKey(resolved)).toBe(app);
    expect(projectPath(resolved)).toBe(app);
    expect(projectFolder(resolved)).toBe(`${HOME}/repos/app-feature`);
    // Whatever order sessions come in, the card shows the shortest path.
    const physical = summary('p', {
      ...folder('/Volumes/data/repos/app'),
      project: { key: '/Volumes/data/repos/app', path: '/Volumes/data/repos/app', worktree: null },
    });
    const viaLink = summary('l', {
      ...folder(app),
      project: { key: '/Volumes/data/repos/app', path: app, worktree: null },
    });
    for (const sessions of [
      [physical, viaLink],
      [viaLink, physical],
    ]) {
      expect(
        groupProjects(sessions, { home: HOME }).map(({ name, path }) => ({ name, path })),
      ).toEqual([{ name: 'app', path: '~/repos/app' }]);
    }
  });

  it('keeps two directories with the same name apart', () => {
    const projects = groupProjects(
      [summary('b', folder(`${HOME}/b/api`)), summary('a', folder(`${HOME}/a/api`))],
      { home: HOME },
    );
    expect(projects.map(({ name, path }) => ({ name, path }))).toEqual([
      { name: 'api', path: '~/a/api' },
      { name: 'api', path: '~/b/api' },
    ]);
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

  it('keeps the cards in place while their sessions change status', () => {
    // Each step is the sessions after one status change.
    const steps: SessionSummary[][] = [
      [one('working', 100), two('working', 200)],
      // working → idle → working
      [one('idle', 300), two('working', 200)],
      [one('working', 400), two('working', 200)],
      // a needs-you round trip on the other card
      [one('working', 400), two('needs_you', 500)],
      [one('working', 400), two('working', 600)],
      // and the other way round
      [one('needs_you', 800), two('idle', 700)],
      [one('working', 900), two('idle', 700)],
    ];

    for (const sessions of steps) {
      expect(groupProjects(sessions.toReversed()).map((project) => project.id)).toEqual([
        '/w/one',
        '/w/two',
      ]);
    }
  });

  it('orders cards by name, ignoring case, with the no-directory group last', () => {
    const projects = groupProjects([
      summary('n', folder(null)),
      summary('z', folder('/w/zeta')),
      summary('b', folder('/w/Beta')),
      summary('a', folder('/w/alpha')),
    ]);
    expect(projects.map((project) => project.name)).toEqual([
      'alpha',
      'Beta',
      'zeta',
      NO_DIRECTORY_NAME,
    ]);
  });

  it(`shows the ${MAX_ENDED_ROWS} most recent Ended rows and counts the rest`, () => {
    const ended = Array.from({ length: MAX_ENDED_ROWS + 2 }, (_, index) =>
      summary(`e${index}`, { status: 'ended', status_since: 1000 + index }),
    );
    const [project] = groupProjects([summary('live', { status: 'working' }), ...ended]);

    expect(ids(project?.sessions ?? [])).toEqual(['live', 'e4', 'e3', 'e2']);
    expect(project?.hiddenEnded).toBe(2);
    expect(project?.counts.ended).toBe(MAX_ENDED_ROWS + 2);
    expect(project?.summary).toBe(`1 working · ${MAX_ENDED_ROWS + 2} ended`);
    expect(hiddenEndedText(2)).toBe('2 more ended');

    const [exact] = groupProjects(ended.slice(0, MAX_ENDED_ROWS));
    expect(exact?.sessions).toHaveLength(MAX_ENDED_ROWS);
    expect(exact?.hiddenEnded).toBe(0);
  });

  it('shows full paths until the home directory is known', () => {
    const projects = groupProjects(fixture());
    expect(projects.map((project) => project.path)).toEqual([
      `${HOME}/work/alpha`,
      `${HOME}/work/beta`,
      '/srv/gamma',
      null,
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
    expect(summarize({ needs_you: 1, working: 0, unread: 0, idle: 3, ended: 2 })).toBe(
      '1 needs you · 3 idle · 2 ended',
    );
  });

  it('counts Unread apart from Idle, before it', () => {
    expect(summarize({ needs_you: 1, working: 1, unread: 2, idle: 1, ended: 0 })).toBe(
      '1 needs you · 1 working · 2 unread · 1 idle',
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
          attention: {
            request: { type: 'permission' },
            since: 1,
            agent_id: null,
            mcp_server: null,
          },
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

const inAppWorktree = (worktree: { name: string; branch: string | null } | null) =>
  summary('s', { project: { key: '/w/app', path: '/w/app', worktree } });

describe('worktreeLabel', () => {
  it('names the branch, else the worktree, and nothing outside a linked worktree', () => {
    expect(worktreeLabel(inAppWorktree({ name: 'app-feature', branch: 'feature/login' }))).toEqual({
      text: 'feature/login',
      description: 'Worktree app-feature, branch feature/login',
    });
    expect(worktreeLabel(inAppWorktree({ name: 'x', branch: null }))).toEqual({
      text: 'x',
      description: 'Worktree x',
    });
    expect(worktreeLabel(inAppWorktree(null))).toBeNull();
    expect(worktreeLabel(summary('u', { project: null }))).toBeNull();
  });
});

/** The title of an untitled session whose latest prompt preview is `preview`. */
const injected = (preview: string) =>
  sessionTitle(summary('i', { title: null, last_prompt_preview: preview }));

describe('sessionTitle', () => {
  it("uses the resolved title (custom, else Desktop's), then the last prompt, then a placeholder", () => {
    // The backend resolves `title`: a custom title, else Claude Desktop's title for the session.
    expect(sessionTitle(summary('d', { title: 'Write the docs', last_prompt_preview: 'Go' }))).toBe(
      'Write the docs',
    );
    expect(sessionTitle(summary('n', { title: null, last_prompt_preview: 'Go' }))).toBe('Go');
  });

  it("uses the agent's title, then the last prompt, then a placeholder", () => {
    expect(sessionTitle(summary('t', { title: 'Fix login' }))).toBe('Fix login');
    expect(sessionTitle(summary('p', { title: ' ', last_prompt_preview: 'Run it' }))).toBe(
      'Run it',
    );
    expect(sessionTitle(summary('u', { title: null }))).toBe('Untitled session');
    expect(
      sessionTitle(
        summary('w', { title: null, last_prompt_preview: '  ', last_message_preview: 'Done.' }),
      ),
    ).toBe('Untitled session');
  });

  it('follows the latest prompt of a session nobody named', () => {
    // Claude Code sends `session_title` only for a named session, so an unnamed one is titled by
    // its latest prompt, turn after turn.
    const first = summary('u', { title: null, last_prompt_preview: 'Add the schema field' });
    expect(sessionTitle(first)).toBe('Add the schema field');
    expect(sessionTitle({ ...first, last_prompt_preview: 'Now fix the tests' })).toBe(
      'Now fix the tests',
    );
    // Naming it (`/rename`) wins over any prompt.
    expect(sessionTitle({ ...first, title: 'Project folder fix' })).toBe('Project folder fix');
  });

  it('skips blocks an app injected ahead of the prompt', () => {
    expect(
      injected('<system-reminder>\nLinked sessions now\n</system-reminder>\nFix login bug'),
    ).toBe('Fix login bug');
    // Nothing but blocks: the next title source.
    expect(injected('<system-reminder>a</system-reminder> <command-name>b</command-name>')).toBe(
      'Untitled session',
    );
    // A stored preview cut off inside a leading block: the next title source too.
    const cutOff = '<system-reminder>\n## The user forked this session from ';
    expect(injected(`${cutOff}${'x'.repeat(499 - cutOff.length)}…`)).toBe('Untitled session');
    // A tag the user wrote is theirs, even at the start.
    expect(injected('Fix <b>login</b> bug')).toBe('Fix <b>login</b> bug');
    expect(injected('<br> tags render wrong in Safari')).toBe('<br> tags render wrong in Safari');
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

describe('emptyState', () => {
  it('names no launcher, and does not promise sessions while the connection is unknown', () => {
    expect(emptyState(false, 'unknown')).toEqual({
      title: 'No sessions yet',
      hint: 'Claude Code sessions, from the terminal or Claude Desktop, show up here under their project as soon as they start.',
      note: 'They appear once Claude Code is connected to Nakama.',
    });
    expect(emptyState(false, 'connected').note).toBeNull();
  });

  it('says when every project has aged out', () => {
    expect(emptyState(true, 'unknown')).toEqual({
      title: 'No recent sessions',
      hint: 'Sessions leave Home an hour after they end. New Claude Code sessions show up here as soon as they start.',
      note: null,
    });
  });

  it('points at connecting when nothing is connected', () => {
    for (const hasSessions of [false, true]) {
      expect(emptyState(hasSessions, 'none').title).toBe('Nothing connected');
    }
  });

  it('never assumes a terminal launch', () => {
    for (const hasSessions of [false, true]) {
      for (const connection of ['unknown', 'connected', 'none'] as const) {
        const { title, hint, note } = emptyState(hasSessions, connection);
        expect(`${title} ${hint} ${note ?? ''}`).not.toMatch(/\bin a terminal\b|`?claude`? in/);
      }
    }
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

/** A row tree as ids: `id` alone, or `[id, children]`. */
type Shape = string | [string, Shape[]];
const shape = (node: SessionNode): Shape =>
  node.children.length === 0
    ? node.session.key.id
    : [node.session.key.id, node.children.map(shape)];

const key = (id: string) => ({ source: 'claude-code' as const, id });

/** An ended session, started from `parent` if given. */
const ended = (id: string, since: number, parent: string | null = null) =>
  summary(id, { status: 'ended', status_since: since, parent: parent ? key(parent) : null });

describe('groupProjects nesting', () => {
  it('nests a session under the session that started it when both are in one card', () => {
    const sessions = [
      summary('lead', { title: 'Fix login bug', status_since: 100 }),
      summary('docs', { title: 'Write the docs', parent: key('lead'), status_since: 300 }),
      summary('tests', { title: 'Add tests', parent: key('lead'), status_since: 200 }),
      summary('deeper', { parent: key('docs'), status_since: 50 }),
      summary('other', { status_since: 150 }),
    ];
    const [card] = groupProjects(sessions);
    expect(card?.rows.map(shape)).toEqual([[`lead`, [['docs', ['deeper']], 'tests']], 'other']);
    // Display order: each row, then the rows nested under it.
    expect(ids(card?.sessions ?? [])).toEqual(['lead', 'docs', 'deeper', 'tests', 'other']);
    const docs = card?.rows[0]?.children[0];
    expect(docs?.parentTitle).toBe('Fix login bug');
    expect(docs?.startedFrom).toBeNull();
    expect(card?.rows[0]?.parentTitle).toBeNull();
  });

  it('names the parent on a session whose parent is in another card', () => {
    const sessions = [
      summary('lead', { ...folder('/w/one'), title: 'Fix login bug' }),
      summary('docs', { ...folder('/w/two'), parent: key('lead') }),
      summary('orphan', { ...folder('/w/two'), parent: key('gone') }),
      summary('nameless', { ...folder('/w/two'), parent: key('untitled') }),
      summary('untitled', { ...folder('/w/three'), title: null, last_prompt_preview: 'Run it' }),
    ];
    const byId = new Map(
      groupProjects(sessions)
        .flatMap((project) => project.rows)
        .map((row) => [row.session.key.id, row]),
    );
    expect(byId.get('docs')?.startedFrom).toBe('Fix login bug');
    expect(byId.get('docs')?.parentTitle).toBeNull();
    expect(byId.get('nameless')?.startedFrom).toBe('Run it');
    // A parent Nakama does not know is not named.
    expect(byId.get('orphan')?.startedFrom).toBeNull();
    expect(byId.get('lead')?.startedFrom).toBeNull();
    expect(startedFromText('Fix login bug')).toBe('Started from Fix login bug');
  });

  it('names the parent of a Desktop child that joined a repository through its cwd', () => {
    // Both started in per-session folders outside any repository. The child worked in `app`, so
    // the backend placed it on `app`'s card; the parent stayed on its own folder's card.
    const app = { key: '/repos/app', path: '/repos/app', worktree: null };
    const sessions = [
      summary('lead', { ...folder('/scratch/lead'), title: 'Fix login bug' }),
      summary('child', {
        ...folder('/scratch/child'),
        cwd: '/repos/app',
        project: app,
        parent: key('lead'),
      }),
      summary('peer', { ...folder('/scratch/peer'), project: app, title: 'Review' }),
      summary('nested', { ...folder('/scratch/nested'), project: app, parent: key('peer') }),
    ];
    const projects = groupProjects(sessions);
    const card = projects.find((project) =>
      project.rows.some((row) => row.session.key.id === 'child'),
    );
    expect(card?.path).toBe('/repos/app');
    const byId = new Map(
      projects
        .flatMap((project) => project.rows.concat(project.rows.flatMap((row) => row.children)))
        .map((row) => [row.session.key.id, row]),
    );
    expect(byId.get('child')?.startedFrom).toBe('Fix login bug');
    expect(byId.get('child')?.parentTitle).toBeNull();
    // A child that joined the same repository as its parent is nested under it.
    expect(byId.get('nested')?.parentTitle).toBe('Review');
    expect(byId.get('nested')?.startedFrom).toBeNull();
  });

  it('orders rows by their most urgent session, and keeps cards alphabetical', () => {
    const sessions = [
      summary('ended-lead', { ...folder('/w/b'), status: 'ended', status_since: 10 }),
      summary('child', {
        ...folder('/w/b'),
        status: 'needs_you',
        status_since: 5,
        parent: key('ended-lead'),
        attention: {
          request: { type: 'permission', tool_name: 'Bash' },
          since: 5,
          agent_id: null,
          mcp_server: null,
        },
      }),
      summary('working', { ...folder('/w/b'), status: 'working', status_since: 1 }),
      summary('a-row', { ...folder('/w/a'), parent: key('working') }),
    ];
    const projects = groupProjects(sessions);
    expect(projects.map((project) => project.name)).toEqual(['a', 'b']);
    expect(projects[1]?.rows.map(shape)).toEqual([['ended-lead', ['child']], 'working']);
  });

  it('counts an ended row with its ended children as one of the ended rows it shows', () => {
    const sessions = [
      ended('e1', 100),
      ended('e1-child', 90, 'e1'),
      ended('e2', 80),
      ended('e3', 70),
      ended('e4', 60),
      ended('e4-child', 50, 'e4'),
    ];
    const [card] = groupProjects(sessions);
    expect(card?.rows.map(shape)).toEqual([['e1', ['e1-child']], 'e2', 'e3']);
    expect(card?.hiddenEnded).toBe(2);
    expect(MAX_ENDED_ROWS).toBe(3);
  });

  it('caps the ended rows nested under a live row and counts the rest on that row', () => {
    const sessions = [
      summary('lead', { status: 'idle', status_since: 1_000 }),
      ...Array.from({ length: 40 }, (_, index) =>
        ended(`child-${String(index).padStart(2, '0')}`, 100 + index, 'lead'),
      ),
      summary('working-child', {
        status: 'working',
        status_since: 50,
        parent: key('lead'),
      }),
    ];
    const [card] = groupProjects(sessions);
    const lead = card?.rows[0];
    expect(card?.rows).toHaveLength(1);
    expect(lead?.children.map(shape)).toEqual([
      'working-child',
      'child-39',
      'child-38',
      'child-37',
    ]);
    expect(lead?.hiddenEnded).toBe(37);
    expect(card?.hiddenEnded).toBe(0);
    expect(card?.sessions).toHaveLength(5);
  });

  it('counts the rows a hidden ended row had left out itself', () => {
    const sessions = [
      ended('e1', 100),
      ended('e2', 90),
      ended('e3', 80),
      ended('hidden', 70),
      // `hidden` shows three of its eight ended children and counts five; all nine are hidden.
      ...Array.from({ length: 8 }, (_, index) =>
        ended(`hidden-child-${index}`, 60 - index, 'hidden'),
      ),
      // A grandchild level: `e4` hides one of its children's own children too.
      ended('e4', 50),
      ended('e4-child', 40, 'e4'),
      ...Array.from({ length: 4 }, (_, index) =>
        ended(`e4-grandchild-${index}`, 30 - index, 'e4-child'),
      ),
    ];
    const [card] = groupProjects(sessions);
    expect(card?.rows.map(shape)).toEqual(['e1', 'e2', 'e3']);
    // hidden: 1 + 8; e4: 1 + 1 + 4.
    expect(card?.hiddenEnded).toBe(15);
    expect((card?.sessions.length ?? 0) + (card?.hiddenEnded ?? 0)).toBe(sessions.length);
  });

  it('never loses a session whose parents form a cycle, nor nests one under itself', () => {
    const sessions = [
      summary('x', { parent: key('y'), status_since: 2 }),
      summary('y', { parent: key('x'), status_since: 1 }),
      summary('self', { parent: key('self'), status_since: 3 }),
    ];
    const [card] = groupProjects(sessions);
    expect(ids(card?.sessions ?? []).toSorted()).toEqual(['self', 'x', 'y']);
    expect(card?.rows.map(shape)).toEqual(['self', ['x', ['y']]]);
  });
});

describe('ended sessions leave Home after an hour (HOM-7)', () => {
  const MINUTE_US = 60 * 1_000_000;
  const NOW_US = 100 * ENDED_ON_HOME_US;
  const endedAgo = (id: string, minutes: number, overrides: Partial<SessionSummary> = {}) =>
    summary(id, { status: 'ended', status_since: NOW_US - minutes * MINUTE_US, ...overrides });
  const shown = (sessions: readonly SessionSummary[], nowUs = NOW_US): string[] =>
    groupProjects(sessions, { nowUs }).flatMap((project) => ids(project.sessions));

  it('is one hour, as one constant', () => {
    expect(ENDED_ON_HOME_US).toBe(60 * 60 * 1_000_000);
  });

  it('shows a session that ended 59 minutes ago, not one that ended 61 minutes ago', () => {
    expect(shown([endedAgo('recent', 59), endedAgo('old', 61)])).toEqual(['recent']);
  });

  it('leaves at the hour exactly', () => {
    const session = endedAgo('edge', 60);
    expect(hasLeftHome(session, NOW_US - 1)).toBe(false);
    expect(hasLeftHome(session, NOW_US)).toBe(true);
    // Only ended sessions leave, however old their status.
    expect(hasLeftHome(summary('idle', { status_since: 0 }), NOW_US)).toBe(false);
  });

  it('drops a project whose sessions have all left; a live session keeps its card', () => {
    const projects = groupProjects(
      [
        endedAgo('gone', 61, folder('/w/gone')),
        endedAgo('gone-too', 300, folder('/w/gone')),
        endedAgo('old', 120, folder('/w/kept')),
        summary('live', { ...folder('/w/kept'), status: 'idle', status_since: 0 }),
      ],
      { nowUs: NOW_US },
    );
    expect(projects.map((project) => [project.name, ids(project.sessions)])).toEqual([
      ['kept', ['live']],
    ]);
    // A session that left is not counted in the card's summary either.
    expect(projects[0]?.summary).toBe('1 idle');
  });

  it('applies to ended sessions nested under a live parent', () => {
    const parent = { source: 'claude-code' as const, id: 'lead' };
    const [card] = groupProjects(
      [
        summary('lead', { status: 'working', status_since: NOW_US - MINUTE_US }),
        endedAgo('child-recent', 10, { parent }),
        endedAgo('child-old', 90, { parent }),
      ],
      { nowUs: NOW_US },
    );
    expect(
      card?.rows.map((row) => [row.session.key.id, ids(row.children.map((c) => c.session))]),
    ).toEqual([['lead', ['child-recent']]]);
  });

  it('names a parent that has left Home on its live child', () => {
    const [card] = groupProjects(
      [
        endedAgo('lead', 90, { title: 'Plan the release' }),
        summary('child', { status: 'idle', parent: { source: 'claude-code', id: 'lead' } }),
      ],
      { nowUs: NOW_US },
    );
    expect(card?.rows.map((row) => [row.session.key.id, row.startedFrom])).toEqual([
      ['child', 'Plan the release'],
    ]);
  });

  it('counts only sessions still inside the hour in "N more ended"', () => {
    const recent = Array.from({ length: MAX_ENDED_ROWS + 2 }, (_, index) =>
      endedAgo(`recent-${index}`, 10 + index),
    );
    const old = Array.from({ length: 7 }, (_, index) => endedAgo(`old-${index}`, 61 + index));
    const [card] = groupProjects([summary('live', { status: 'working' }), ...recent, ...old], {
      nowUs: NOW_US,
    });
    expect(card?.hiddenEnded).toBe(2);
    expect(card?.counts.ended).toBe(MAX_ENDED_ROWS + 2);
  });

  it('counts only nested sessions still inside the hour on their row', () => {
    const parent = { source: 'claude-code' as const, id: 'lead' };
    const [card] = groupProjects(
      [
        summary('lead', { status: 'idle' }),
        ...Array.from({ length: MAX_ENDED_ROWS + 1 }, (_, index) =>
          endedAgo(`c${index}`, 5 + index, { parent }),
        ),
        ...Array.from({ length: 4 }, (_, index) => endedAgo(`o${index}`, 70 + index, { parent })),
      ],
      { nowUs: NOW_US },
    );
    expect(card?.rows[0]?.hiddenEnded).toBe(1);
  });

  /** A stale end (ING-6), stamped when it is found after a day without events. */
  const stale = (minutes: number) =>
    endedAgo('quiet', minutes, { end_reason: 'stale', last_event_kind: 'session.ended' });

  it('treats a stale end (ING-6) like any other end, and shows a revived session again', () => {
    expect(shown([stale(59)])).toEqual(['quiet']);
    expect(groupProjects([stale(59)], { nowUs: NOW_US })[0]?.summary).toBe('1 ended');
    expect(shown([stale(61)])).toEqual([]);
    // Any newer event revives it: it is live again and on Home whatever its old end.
    const revived = summary('quiet', {
      status: 'idle',
      status_since: NOW_US - 5 * MINUTE_US,
      end_reason: null,
    });
    expect(shown([revived])).toEqual(['quiet']);
  });

  it('leaves nothing out without a clock', () => {
    expect(shown([endedAgo('old', 6000)], Number.NEGATIVE_INFINITY)).toEqual(['old']);
    expect(ids(groupProjects([endedAgo('old', 6000)])[0]?.sessions ?? [])).toEqual(['old']);
  });

  describe('leftHomeHorizon', () => {
    it('is the last instant a session left, at or before now', () => {
      const sessions = [endedAgo('a', 61), endedAgo('b', 90), endedAgo('c', 59)];
      expect(leftHomeHorizon(sessions, NOW_US)).toBe(NOW_US - MINUTE_US);
      // Grouping at the horizon leaves out the same sessions as grouping at now.
      expect(shown(sessions, leftHomeHorizon(sessions, NOW_US))).toEqual(shown(sessions));
    });

    it('changes only when another session leaves', () => {
      const sessions = [endedAgo('a', 61), endedAgo('c', 59)];
      const at = (minutes: number) => leftHomeHorizon(sessions, NOW_US + minutes * MINUTE_US);
      expect(at(0)).toBe(at(0.5));
      expect(at(1)).toBe(NOW_US + MINUTE_US);
    });

    it('is moved by ended sessions only, however long a live one has been idle', () => {
      const idle = summary('idle', { status: 'idle', status_since: 0 });
      expect(leftHomeHorizon([idle], NOW_US)).toBe(Number.NEGATIVE_INFINITY);
      expect(leftHomeHorizon([idle, endedAgo('a', 61)], NOW_US)).toBe(NOW_US - MINUTE_US);
    });

    it('is minus infinity when no session has left', () => {
      expect(leftHomeHorizon([endedAgo('a', 30), summary('idle')], NOW_US)).toBe(
        Number.NEGATIVE_INFINITY,
      );
    });
  });
});

describe('pinned projects (HOM-6)', () => {
  const MINUTE_US = 60 * 1_000_000;
  const NOW_US = 100 * ENDED_ON_HOME_US;
  const at = (dir: string, id = dir) =>
    summary(id, { ...folder(`/w/${dir}`), status: 'idle', status_since: NOW_US - MINUTE_US });
  const sessions = [
    at('delta'),
    at('alpha'),
    at('charlie'),
    at('bravo'),
    summary('none', folder(null)),
  ];
  const order = (pins: readonly string[]) =>
    groupProjects(sessions, { nowUs: NOW_US, pins }).map((project) => [project.name, project.pin]);

  it('puts pinned projects first, in pin order, then the rest alphabetically', () => {
    expect(order(['/w/charlie', '/w/alpha'])).toEqual([
      ['charlie', 0],
      ['alpha', 1],
      ['bravo', null],
      ['delta', null],
      [NO_DIRECTORY_NAME, null],
    ]);
  });

  it('returns an unpinned project to its alphabetical place', () => {
    expect(order(['/w/delta', '/w/bravo']).map(([name]) => name)).toEqual([
      'delta',
      'bravo',
      'alpha',
      'charlie',
      NO_DIRECTORY_NAME,
    ]);
    expect(order(['/w/bravo']).map(([name]) => name)).toEqual([
      'bravo',
      'alpha',
      'charlie',
      'delta',
      NO_DIRECTORY_NAME,
    ]);
    expect(order([]).map(([name]) => name)).toEqual([
      'alpha',
      'bravo',
      'charlie',
      'delta',
      NO_DIRECTORY_NAME,
    ]);
  });

  it('matches a pin to the card’s key, trailing slash or not; skips blanks and repeats', () => {
    expect(order(['  ', '/w/delta/', '/w/delta', '/w/alpha']).slice(0, 2)).toEqual([
      ['delta', 0],
      ['alpha', 1],
    ]);
  });

  it('never reorders the rows inside a pinned card', () => {
    const rows = [
      summary('w', {
        ...folder('/w/alpha'),
        status: 'working',
        status_since: NOW_US - 5 * MINUTE_US,
      }),
      summary('n', {
        ...folder('/w/alpha'),
        status: 'needs_you',
        status_since: NOW_US - MINUTE_US,
      }),
      summary('i', { ...folder('/w/alpha'), status: 'idle', status_since: NOW_US - MINUTE_US }),
    ];
    const unpinned = groupProjects(rows, { nowUs: NOW_US });
    const pinned = groupProjects(rows, { nowUs: NOW_US, pins: ['/w/alpha'] });
    expect(ids(pinned[0]!.sessions)).toEqual(ids(unpinned[0]!.sessions));
    expect(ids(pinned[0]!.sessions)).toEqual(['n', 'w', 'i']);
  });

  it('keeps a pinned project whose sessions have all left Home, as an empty card', () => {
    const gone = summary('gone', {
      ...folder('/Users/dev/work/gone'),
      project: { key: '/Volumes/Data/gone', path: '/Users/dev/work/gone', worktree: null },
      status: 'ended',
      status_since: NOW_US - 2 * ENDED_ON_HOME_US,
    });
    const unpinned = groupProjects([gone, at('alpha')], { nowUs: NOW_US, home: HOME });
    expect(unpinned.map((project) => project.name)).toEqual(['alpha']);

    const [card, other] = groupProjects([gone, at('alpha')], {
      nowUs: NOW_US,
      home: HOME,
      pins: ['/Volumes/Data/gone'],
    });
    expect(card).toMatchObject({
      id: '/Volumes/Data/gone',
      name: 'gone',
      // The path as its sessions wrote it, not the resolved key.
      path: '~/work/gone',
      rows: [],
      sessions: [],
      summary: '',
      pin: 0,
    });
    expect(other?.name).toBe('alpha');
  });

  it('keeps a pinned project with no session at all, named from its folder', () => {
    const [card] = groupProjects([], { home: HOME, pins: [`${HOME}/work/quiet`] });
    expect(card).toMatchObject({ name: 'quiet', path: '~/work/quiet', rows: [], pin: 0 });
    expect(card?.counts).toEqual({ needs_you: 0, working: 0, unread: 0, idle: 0, ended: 0 });
  });

  it('keeps spaces at the ends of a folder name in the key, as the store does', () => {
    const spaced = [
      summary('trailing', { ...folder('/w/alpha '), status: 'idle', status_since: NOW_US }),
      summary('leading', { ...folder('/w/ beta/'), status: 'idle', status_since: NOW_US }),
      at('alpha'),
    ];
    expect(spaced.map((session) => projectKey(session))).toEqual([
      '/w/alpha ',
      '/w/ beta',
      '/w/alpha',
    ]);
    // Pinned as the store keeps them: each matches its own card, not its trimmed twin, and no
    // extra empty card appears.
    const projects = groupProjects(spaced, { nowUs: NOW_US, pins: ['/w/alpha ', '/w/ beta'] });
    expect(projects.map((project) => [project.id, project.pin, project.sessions.length])).toEqual([
      ['/w/alpha ', 0, 1],
      ['/w/ beta', 1, 1],
      ['/w/alpha', null, 1],
    ]);
  });

  it('labels the pin button with what it does', () => {
    expect(pinLabel({ name: 'alpha', pin: null })).toBe('Pin alpha');
    expect(pinLabel({ name: 'alpha', pin: 2 })).toBe('Unpin alpha');
  });
});

const card = (dir: string) => `/srv/${dir}`;

/** Unread in `/srv/omega`, its last message `seconds` ago. */
const unread = (id: string, seconds: number, overrides: Partial<SessionSummary> = {}) =>
  summary(id, {
    ...folder(card('omega')),
    status: 'idle',
    status_since: agoUs(seconds),
    last_message_at: agoUs(seconds),
    unread: true,
    ...overrides,
  });
const omega = (id: string, status: SessionStatus, seconds: number) =>
  summary(id, { ...folder(card('omega')), status, status_since: agoUs(seconds) });
/** One card with a session in each status, two of them Unread. */
const omegaCard = () => [
  omega('ended', 'ended', 30),
  omega('idle', 'idle', 10),
  unread('older', 300),
  unread('newer', 120),
  omega('working', 'working', 600),
  omega('needs', 'needs_you', 900),
];

describe('Unread in Projects (HOM-5)', () => {
  it('orders rows Needs you, Working, Unread (newest message first), Idle, Ended', () => {
    const [project] = groupProjects(omegaCard());
    expect(ids(project?.sessions ?? [])).toEqual([
      'needs',
      'working',
      'newer',
      'older',
      'idle',
      'ended',
    ]);
  });

  it('orders Unread by the newest message, not by when the session went Idle', () => {
    // `late` went Idle first but its newest message came last (a message trimmed then restored).
    const [project] = groupProjects([
      unread('early', 60),
      unread('late', 600, { last_message_at: agoUs(5) }),
    ]);
    expect(ids(project?.sessions ?? [])).toEqual(['late', 'early']);
  });

  it('counts Unread apart from Idle in the summary', () => {
    const [project] = groupProjects(omegaCard());
    expect(project?.counts).toEqual({ needs_you: 1, working: 1, unread: 2, idle: 1, ended: 1 });
    expect(project?.summary).toBe('1 needs you · 1 working · 2 unread · 1 idle · 1 ended');
  });

  it('shows Unread only on Idle sessions', () => {
    expect(rowStatus(unread('u', 10))).toBe('unread');
    expect(rowStatus(unread('w', 10, { status: 'working' }))).toBe('working');
    expect(rowStatus(omega('i', 'idle', 10))).toBe('idle');
  });

  it('keeps a session just read among the Unread rows while asked to', () => {
    const read = omegaCard();
    const newer = read.findIndex((session) => session.key.id === 'newer');
    read[newer] = { ...read[newer]!, unread: false };
    const [moved] = groupProjects(read);
    expect(ids(moved?.sessions ?? [])).toEqual([
      'needs',
      'working',
      'older',
      'idle',
      'newer',
      'ended',
    ]);
    const [kept] = groupProjects(read, { keptUnread: new Set(['claude-code:newer']) });
    expect(ids(kept?.sessions ?? [])).toEqual([
      'needs',
      'working',
      'newer',
      'older',
      'idle',
      'ended',
    ]);
    // It is counted, and shown, as what it is now: Idle.
    expect(kept?.summary).toBe('1 needs you · 1 working · 1 unread · 2 idle · 1 ended');
  });

  it('orders a tree by its Unread child before an Idle tree', () => {
    const [project] = groupProjects([
      omega('idle-top', 'idle', 5),
      omega('parent', 'ended', 30),
      unread('child', 400, { parent: { source: 'claude-code', id: 'parent' } }),
    ]);
    expect(project?.rows.map((row) => row.session.key.id)).toEqual(['parent', 'idle-top']);
  });
});

/** A session's tool and source, as `toolLabel` reads them. */
const reportedBy = (tool: SessionSummary['tool'], source: Source = 'claude-code') => ({
  tool,
  key: { source, id: 'tool' },
});

describe('toolLabel', () => {
  it('shows nothing for Claude Code, or while a Claude Code session has not named its tool', () => {
    expect(toolLabel(reportedBy({ kind: 'claude_code' }))).toBeNull();
    expect(toolLabel(reportedBy(null))).toBeNull();
  });

  it('names the integration while another source has not named its tool', () => {
    expect(toolLabel(reportedBy(null, 'opencode'))).toEqual({
      name: 'OpenCode',
      description: null,
    });
    // A tool it names wins.
    expect(toolLabel(reportedBy({ kind: 'other_agent', name: 'Cursor' }, 'opencode'))?.name).toBe(
      'Cursor',
    );
  });

  it('names another agent by its own name, and a Claude Code job as one', () => {
    expect(toolLabel(reportedBy({ kind: 'other_agent', name: ' Cursor ' }))).toEqual({
      name: 'Cursor',
      description: null,
    });
    expect(toolLabel(reportedBy({ kind: 'claude_code_background_job' }))).toEqual({
      name: 'Background job',
      description: null,
    });
    expect(toolLabel(reportedBy({ kind: 'other_agent', name: '  ' }))).toEqual({
      name: UNKNOWN_TOOL,
      description: null,
    });
  });

  it('says which process reported an unknown tool, when it is known', () => {
    expect(toolLabel(reportedBy({ kind: 'unknown', process_name: 'node' }))).toEqual({
      name: 'Unknown tool',
      description: 'Reported by an unrecognized process named node. Not Claude Code.',
    });
    expect(toolLabel(reportedBy({ kind: 'unknown', process_name: null }))).toEqual({
      name: 'Unknown tool',
      description: 'Reported by a process Nakama did not recognize. Not Claude Code.',
    });
    expect(toolLabel(reportedBy({ kind: 'unknown' }))?.description).toBe(
      'Reported by a process Nakama did not recognize. Not Claude Code.',
    );
  });
});
