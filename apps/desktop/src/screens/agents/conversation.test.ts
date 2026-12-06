import { describe, expect, it } from 'vitest';

import type { Item, Question, ToolCall } from '../../bindings';
import {
  applyChange,
  compactionText,
  decisionText,
  emptyConversation,
  openErrorText,
  promptByline,
  questionView,
  slashText,
  toolDetail,
  toolInput,
} from './conversation';
import {
  CLEAN_STATS,
  conversationFixture,
  longConversation,
  openedWith,
} from './conversationFixtures';

const RESPONSE = { message_id: null, model: null };

function call(name: string, input: ToolCall['input']): ToolCall {
  return { tool_use_id: 't', name, input, response: RESPONSE, status: 'succeeded' };
}

function text(id: string, body: string): Item {
  return { id, kind: 'text', text: body, response: RESPONSE };
}

describe('applyChange', () => {
  it('keeps items in the order they were written, and replaces an updated one in place', () => {
    const state = emptyConversation();
    for (const change of openedWith(conversationFixture())) applyChange(state, change);
    expect(state.loaded).toBe(true);
    expect(state.items.map((item) => item.id)).toEqual(
      conversationFixture().map((item) => item.id),
    );

    const keys = state.keys;
    expect(keys).toEqual(conversationFixture().map((item) => item.id));
    applyChange(state, {
      event: 'items',
      appended: [],
      updated: [text('tx1', 'Changed')],
      usage: [],
      stats: CLEAN_STATS,
    });
    // Nothing added: the feed's keys stay the same array.
    expect(state.keys).toBe(keys);

    const running: Item = { ...text('late', 'more'), at_ms: 1 };
    applyChange(state, {
      event: 'items',
      appended: [running],
      updated: [text('tx1', 'Rewritten')],
      usage: [],
      stats: CLEAN_STATS,
    });
    expect(state.items.at(-1)?.id).toBe('late');
    const rewritten = state.items[state.index.get('tx1') ?? -1];
    expect(rewritten?.kind === 'text' && rewritten.text).toBe('Rewritten');
    expect(state.items.filter((item) => item.id === 'tx1')).toHaveLength(1);
    expect(state.keys).not.toBe(keys);
    expect(state.keys).toEqual(state.items.map((item) => item.id));
  });

  it('forgets everything on a reset', () => {
    const state = emptyConversation();
    for (const change of openedWith(conversationFixture())) applyChange(state, change);
    applyChange(state, { event: 'reset' });
    expect(state).toEqual(emptyConversation());
  });

  it('keeps what was read when the transcript becomes unreadable, until it is read again', () => {
    const state = emptyConversation();
    for (const change of openedWith([text('a', 'kept')])) applyChange(state, change);
    applyChange(state, { event: 'unavailable', reason: 'missing' });
    expect(state.unavailable).toBe('missing');
    expect(state.items).toHaveLength(1);
    applyChange(state, {
      event: 'items',
      appended: [text('b', 'back')],
      updated: [],
      usage: [],
      stats: CLEAN_STATS,
    });
    expect(state.unavailable).toBeNull();
  });

  it('takes a long conversation quickly (PRD 08 AC-3)', () => {
    const items = longConversation(16_667);
    const state = emptyConversation();
    const started = performance.now();
    for (let at = 0; at < items.length; at += 500) {
      applyChange(state, {
        event: 'items',
        appended: items.slice(at, at + 500),
        updated: [],
        usage: [],
        stats: CLEAN_STATS,
      });
    }
    expect(state.items).toHaveLength(items.length);
    expect(state.keys).toHaveLength(items.length);
    expect(performance.now() - started).toBeLessThan(500);
  });
});

describe('toolDetail', () => {
  it('names what a known tool acts on', () => {
    expect(toolDetail(call('Bash', { command: 'pnpm test' }))).toBe('pnpm test');
    expect(toolDetail(call('Edit', { file_path: '/a/b.ts', old_string: 'x' }))).toBe('/a/b.ts');
    expect(toolDetail(call('Grep', { pattern: 'TODO', path: 'src' }))).toBe('TODO');
    expect(toolDetail(call('WebFetch', { url: 'https://example.com/' }))).toBe(
      'https://example.com/',
    );
  });

  it('puts a multi-line command on one line', () => {
    expect(toolDetail(call('Bash', { command: 'cd src &&\n  ls' }))).toBe('cd src && ls');
  });

  it('tries the usual fields for an unknown tool, and says nothing without one', () => {
    expect(toolDetail(call('mcp__files__read', { path: 'notes.md' }))).toBe('notes.md');
    expect(toolDetail(call('TodoWrite', { todos: [] }))).toBeNull();
    expect(toolDetail(call('Bash', 'not an object'))).toBeNull();
  });
});

describe('toolInput', () => {
  it('pretty-prints the input of a tool that is not a command', () => {
    expect(toolInput(call('SendMessage', { to: 'reviewer', message: 'Ready for review.' }))).toBe(
      '{\n  "to": "reviewer",\n  "message": "Ready for review."\n}',
    );
    expect(toolInput(call('mcp__notes__search', { query: 'release', limit: 5 }))).toBe(
      '{\n  "query": "release",\n  "limit": 5\n}',
    );
    expect(
      toolInput(call('Edit', { file_path: '/a/b.ts', old_string: 'x', new_string: 'y' })),
    ).toBe('{\n  "file_path": "/a/b.ts",\n  "old_string": "x",\n  "new_string": "y"\n}');
    expect(toolInput(call('mcp__list__add', [{ name: 'a' }]))).toBe(
      '[\n  {\n    "name": "a"\n  }\n]',
    );
  });

  it('shows none for a command: its line is the code', () => {
    expect(
      toolInput(call('Bash', { command: 'pnpm test', description: 'Run the tests' })),
    ).toBeNull();
  });

  it('shows none when the input says no more than the line', () => {
    expect(toolInput(call('Read', { file_path: '/a/b.ts' }))).toBeNull();
    expect(toolInput(call('mcp__files__read', { path: 'notes.md' }))).toBeNull();
    expect(toolInput(call('TodoWrite', {}))).toBeNull();
    expect(toolInput(call('mcp__list__add', []))).toBeNull();
    expect(toolInput(call('Odd', 'not an object'))).toBeNull();
    expect(toolInput(call('Odd', null))).toBeNull();
  });

  it('shows a single field that is not the line’s', () => {
    expect(toolInput(call('TodoWrite', { todos: [] }))).toBe('{\n  "todos": []\n}');
    expect(toolInput(call('Read', { file_path: '' }))).toBe('{\n  "file_path": ""\n}');
  });
});

describe('decisionText', () => {
  it('says when Nakama decided, and when a call was denied', () => {
    expect(decisionText({ allowed: true, by: 'hook' })).toBe('Allowed from Nakama');
    expect(decisionText({ allowed: false, by: 'hook' })).toBe('Denied from Nakama');
    expect(decisionText({ allowed: false, by: 'user' })).toBe('Denied by you');
    expect(decisionText({ allowed: false, by: 'config' })).toBe(
      'Denied by your permission settings',
    );
  });

  it('leaves the usual allowing unsaid', () => {
    expect(decisionText({ allowed: true, by: 'user' })).toBeNull();
    expect(decisionText({ allowed: true, by: 'config' })).toBeNull();
    expect(decisionText(null)).toBeNull();
  });
});

describe('promptByline', () => {
  it('shows a message Nakama sent as the user’s own, marked', () => {
    expect(promptByline({ text: '', author: { type: 'inbox', sent_from_nakama: true } })).toEqual({
      author: 'You',
      tone: 'own',
      mark: 'Sent from Nakama',
    });
    expect(promptByline({ text: '', author: { type: 'inbox', sent_from_nakama: false } })).toEqual({
      author: 'Message from another session',
      tone: 'other',
      mark: null,
    });
    expect(promptByline({ text: '', author: { type: 'human' } }).author).toBe('You');
    expect(promptByline({ text: '', author: { type: 'other', name: 'cron' } }).author).toBe('cron');
  });
});

describe('questionView', () => {
  const asked = {
    question: 'Which checks?',
    header: 'Checks',
    multi_select: true,
    options: ['Lint', 'Types', 'Tests'],
  };
  const question = (outcome: Question['outcome']): Question => ({
    tool_use_id: 'q',
    questions: [asked],
    outcome,
    response: RESPONSE,
  });

  it('marks the options an answer picked', () => {
    const view = questionView(
      question({
        state: 'answered',
        answers: [{ question: 'Which checks?', answer: 'Lint, Tests' }],
      }),
    );
    expect(view.state).toBe('answered');
    expect(view.questions[0]).toMatchObject({ picked: ['Lint', 'Tests'], other: null });
  });

  it('reads a question answered with no preference as skipped', () => {
    const view = questionView(
      question({ state: 'answered', answers: [{ question: 'Which checks?', answer: null }] }),
    );
    expect(view.questions[0]).toMatchObject({ picked: [], skipped: true });
  });

  it('picks nothing while it waits', () => {
    expect(questionView(question({ state: 'pending' })).questions[0]?.picked).toEqual([]);
  });
});

describe('texts', () => {
  it('says why a conversation could not open', () => {
    expect(openErrorText({ kind: 'no_transcript' }, false).title).toBe('No transcript yet');
    expect(openErrorText({ kind: 'no_transcript' }, true).hint).toContain('does not read');
    expect(openErrorText({ kind: 'storage', message: 'disk I/O error' }, false).hint).toBe(
      'disk I/O error',
    );
    expect(openErrorText({ kind: 'no_session' }, false).title).toBe('The session is gone');
    expect(openErrorText({ kind: 'not_main_window' }, false).hint).toContain('main window');
  });

  it('words commands and compaction', () => {
    expect(slashText('model', 'opus')).toBe('/model opus');
    expect(slashText('/clear', null)).toBe('/clear');
    expect(slashText(null, null)).toBe('Command');
    expect(compactionText(120_000, 18_000)).toBe('Conversation compacted from 120k to 18k tokens');
    expect(compactionText(null, 18_000)).toBe('Conversation compacted');
  });
});
