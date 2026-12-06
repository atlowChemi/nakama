import { describe, expect, it } from 'vitest';

import {
  ANSWER_IN_SESSION,
  answerable,
  answerFailureOf,
  heldAnswerFailureOf,
  sendsWords,
  takesWords,
  tooLong,
  CANNOT_MESSAGE,
  picksOptions,
  questionNote,
  questionReplyOf,
  type QuestionWait,
  SENDS_A_MESSAGE,
  sentLabel,
} from './questions';

const wait: QuestionWait = {
  id: 'claude-code:s1#',
  key: { source: 'claude-code', id: 's1' },
  agentId: null,
  sinceUs: 100,
  origin: 'end_of_turn',
  live: true,
  skipsPrompts: false,
  options: [{ label: 'Commit' }, { label: 'Not yet' }],
};

describe('answerable', () => {
  it('is only the main agent’s end-of-turn question with options, in a live session', () => {
    expect(answerable(wait)).toBe(true);
    expect(answerable({ ...wait, origin: 'ask_user_question' })).toBe(false);
    expect(answerable({ ...wait, origin: 'mcp_elicitation' })).toBe(false);
    // A session that skips permission prompts would hold the message (Q85).
    expect(answerable({ ...wait, skipsPrompts: true })).toBe(false);
    expect(answerable({ ...wait, live: false })).toBe(false);
    expect(answerable({ ...wait, agentId: 'agent-1' })).toBe(false);
    expect(answerable({ ...wait, options: [] })).toBe(false);
  });
});

describe('questionReplyOf', () => {
  it('offers the options, or says to answer in the session (FR-15)', () => {
    expect(questionReplyOf(wait)).toEqual({ state: 'options', held: null });
    expect(questionReplyOf({ ...wait, origin: 'ask_user_question' })).toEqual({
      state: 'session',
    });
  });

  it('says what was done for the wait', () => {
    const sent = { state: 'sent', option: 'Commit' } as const;
    expect(questionReplyOf(wait, sent)).toBe(sent);
  });
});

describe('the notes', () => {
  it('say what a pick does and what happened', () => {
    expect(questionNote({ state: 'options', held: null }, null)).toBe(SENDS_A_MESSAGE);
    expect(questionNote({ state: 'sending', option: 'Commit' }, null)).toBe(SENDS_A_MESSAGE);
    expect(questionNote({ state: 'sent', option: 'Commit' }, null)).toBe('Sent to the session.');
    expect(sentLabel('Commit')).toBe('Sent “Commit”');
    expect(questionNote({ state: 'session' }, 'Terminal')).toBe(ANSWER_IN_SESSION);
    expect(questionNote({ state: 'failed', failure: 'not_asking' }, null)).toBe(
      'Already answered in the session.',
    );
    expect(questionNote({ state: 'failed', failure: 'not_live' }, null)).toBe(CANNOT_MESSAGE);
    expect(questionNote({ state: 'failed', failure: 'no_socket' }, null)).toBe(CANNOT_MESSAGE);
    expect(questionNote({ state: 'failed', failure: 'failed' }, 'Claude Desktop')).toBe(
      'Could not send your answer. Try again, or answer in Claude Desktop.',
    );
  });

  it('keep the options to try again only after a failure to send', () => {
    expect(picksOptions({ state: 'options', held: null })).toBe(true);
    expect(picksOptions({ state: 'sending', option: 'Commit' })).toBe(true);
    expect(picksOptions({ state: 'failed', failure: 'failed' })).toBe(true);
    expect(picksOptions({ state: 'failed', failure: 'unavailable' })).toBe(true);
    expect(picksOptions({ state: 'failed', failure: 'not_asking' })).toBe(false);
    expect(picksOptions({ state: 'failed', failure: 'no_socket' })).toBe(false);
    expect(picksOptions({ state: 'sent', option: 'Commit' })).toBe(false);
    expect(picksOptions({ state: 'session' })).toBe(false);
  });
});

describe('a held AskUserQuestion (Q84)', () => {
  const asked: QuestionWait = { ...wait, origin: 'ask_user_question', live: false };

  it('is answered from here only while Nakama holds the call, sub-agents too', () => {
    expect(answerable(asked)).toBe(false);
    expect(answerable(asked, 'attention-q')).toBe(true);
    expect(answerable({ ...asked, agentId: 'agent-1' }, 'attention-q')).toBe(true);
    expect(answerable({ ...asked, options: [] }, 'attention-q')).toBe(false);
    expect(questionReplyOf(asked)).toEqual({ state: 'session' });
    expect(questionReplyOf(asked, undefined, 'attention-q')).toEqual({
      state: 'options',
      held: 'attention-q',
    });
    // A message never answers an end-of-turn question through a hold.
    expect(questionReplyOf(wait, undefined, 'attention-q')).toEqual({
      state: 'options',
      held: null,
    });
  });

  it('says the session asks too, and reads a rejection', () => {
    expect(questionNote({ state: 'options', held: 'attention-q' }, null)).toBe(
      'Also asking in the session',
    );
    expect(questionNote({ state: 'sending', option: 'feed', held: 'attention-q' }, null)).toBe(
      'Also asking in the session',
    );
    expect(heldAnswerFailureOf({ kind: 'not_pending' })).toBe('not_asking');
    expect(heldAnswerFailureOf({ kind: 'mismatch' })).toBe('failed');
    expect(heldAnswerFailureOf({ kind: 'empty' })).toBe('empty');
    expect(heldAnswerFailureOf({ kind: 'too_long' })).toBe('too_long');
    expect(heldAnswerFailureOf(new Error('ipc'))).toBe('failed');
    // Each says why, and the field stays to fix the words and send again.
    for (const [failure, note] of [
      ['empty', 'Type an answer to send it.'],
      ['too_long', 'At most 20,000 characters.'],
    ] as const) {
      expect(questionNote({ state: 'failed', failure }, null)).toBe(note);
      expect(picksOptions({ state: 'failed', failure })).toBe(true);
    }
  });
});

describe('answerFailureOf', () => {
  it('reads the command’s rejection', () => {
    expect(answerFailureOf({ kind: 'not_live' })).toBe('not_live');
    expect(answerFailureOf({ kind: 'failed', message: 'x' })).toBe('failed');
    expect(answerFailureOf({ kind: 'something new' })).toBe('failed');
    expect(answerFailureOf(new Error('no backend'))).toBe('failed');
  });
});

describe('answers in words, “Other” (Q84)', () => {
  it('takes words that are not blank, up to the backend’s cap in characters', () => {
    expect(sendsWords('Teal')).toBe(true);
    expect(sendsWords(' Teal \n')).toBe(true);
    expect(sendsWords('')).toBe(false);
    expect(sendsWords(' \n\t ')).toBe(false);
    // Blank as the backend sees it: `\s` with U+0085 (NEL), the byte order mark included.
    expect(sendsWords('\u0085')).toBe(false);
    expect(sendsWords('\ufeff\u00a0\u2028\u3000')).toBe(false);
    expect(sendsWords('\u200b')).toBe(true);
    expect(sendsWords('x'.repeat(20_000))).toBe(true);
    expect(tooLong('x'.repeat(20_001))).toBe(true);
    // Characters, as the backend counts them, not UTF-16 units.
    expect(tooLong('😀'.repeat(20_000))).toBe(false);
    expect(sendsWords('😀'.repeat(20_000))).toBe(true);
  });

  it('is offered on Claude Code’s own question only while its options can be picked', () => {
    const asked = { origin: 'ask_user_question' } as const;
    expect(takesWords(asked, { state: 'options', held: 'attention-q' })).toBe(true);
    expect(takesWords(asked, { state: 'sending', option: 'Teal', held: 'attention-q' })).toBe(true);
    expect(takesWords(asked, { state: 'session' })).toBe(false);
    expect(takesWords(asked, { state: 'sent', option: 'Teal' })).toBe(false);
    expect(takesWords(asked, { state: 'failed', failure: 'not_asking' })).toBe(false);
    expect(takesWords({ origin: 'end_of_turn' }, { state: 'options', held: null })).toBe(false);
  });

  it('quotes a long answer cut short once sent', () => {
    expect(sentLabel('x'.repeat(80))).toBe(`Sent “${'x'.repeat(80)}”`);
    expect(sentLabel('x'.repeat(81))).toBe(`Sent “${'x'.repeat(79)}…”`);
  });
});
