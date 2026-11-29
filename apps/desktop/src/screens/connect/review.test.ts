import { describe, expect, it } from 'vitest';

import type { ReviewFile, ReviewLine } from '../../bindings';
import { connectReview } from './fixtures';
import {
  backupText,
  countsLabel,
  diffItems,
  hookEvents,
  noteText,
  purposeText,
  totalText,
} from './review';

function settingsFile(): ReviewFile {
  const file = connectReview().files.find((f) => f.path === '~/.claude/settings.json');
  if (!file) throw new Error('the fixture has no settings.json');
  return file;
}

function line(kind: ReviewLine['kind'], text: string): ReviewLine {
  return { kind, old_line: null, new_line: null, text };
}

describe('review model', () => {
  it('totals the files and lines as the header shows them', () => {
    const review = connectReview();
    const added = review.files.reduce((sum, file) => sum + file.added, 0);
    expect(review.added).toBe(added);
    expect(totalText(review)).toBe(`2 files · +${added} −0`);
  });

  it('says counts in words', () => {
    expect(countsLabel(1, 0)).toBe('1 line added');
    expect(countsLabel(0, 3)).toBe('3 lines removed');
    expect(countsLabel(15, 1)).toBe('15 lines added, 1 removed');
    expect(countsLabel(0, 0)).toBe('no lines changed');
  });

  it('names what each file is for and where its backup goes', () => {
    const [guard, settings] = connectReview().files;
    if (!guard || !settings) throw new Error('the fixture has two files');
    expect(purposeText(guard)).toBe('New file · Guard script');
    expect(backupText(guard)).toBe('New file');
    expect(purposeText(settings)).toBe('Hooks');
    expect(backupText(settings)).toBe(
      'Backed up to ~/.claude/settings.json.nakama-backup before writing',
    );
  });

  it('finds the hook events a group adds, in shell and exec form', () => {
    expect(
      hookEvents([
        line('added', `"command": "'/Users/me/.nakama/bin/nakama-hook' Stop"`),
        line('unchanged', `"command": "'/Users/me/.nakama/bin/nakama-hook' SessionEnd"`),
        line('added', '"args": ["PreToolUse"]'),
        line('added', `"command": "'/Users/me/.nakama/bin/nakama-hook' Stop"`),
      ]),
    ).toEqual(['Stop', 'PreToolUse']);
  });

  it('folds unchanged lines, with a note above each group of changes', () => {
    const file = settingsFile();
    const items = diffItems('connect', file);

    const folds = items.filter((item) => item.type === 'folded');
    const foldedRows = file.rows.filter((row) => row.type === 'folded');
    expect(folds.map((f) => f.type === 'folded' && f.count)).toEqual(
      foldedRows.map((row) => row.type === 'folded' && row.lines.length),
    );
    expect(folds.length).toBeGreaterThan(0);

    const notes = items.filter((item) => item.type === 'note');
    const groups = foldedRows.length + 1;
    expect(notes.length).toBeGreaterThan(0);
    expect(notes.length).toBeLessThanOrEqual(groups);
    const [first, ...rest] = notes.map((n) => n.type === 'note' && n.text);
    expect(first).toMatch(/^Hooks: every Claude Code session reports its status to Nakama\./u);
    for (const note of rest) expect(note).toMatch(/^Hooks: Adds/u);

    // Every line of the diff is shown except the folded ones.
    const shown = items.filter((item) => item.type === 'line').length;
    const total = file.rows.reduce(
      (sum, row) => sum + (row.type === 'line' ? 1 : row.lines.length),
      0,
    );
    const hidden = foldedRows.reduce(
      (sum, row) => sum + (row.type === 'folded' ? row.lines.length : 0),
      0,
    );
    expect(shown).toBe(total - hidden);
  });

  it('shows an opened fold’s lines after it', () => {
    const file = settingsFile();
    const fold = file.rows.findIndex((row) => row.type === 'folded');
    const row = file.rows[fold];
    if (row?.type !== 'folded') throw new Error('the fixture has a fold');
    const closed = diffItems('connect', file).filter((item) => item.type === 'line').length;
    const items = diffItems('connect', file, new Set([fold]));
    expect(items.filter((item) => item.type === 'line').length).toBe(closed + row.lines.length);
    const at = items.findIndex((item) => item.type === 'folded' && item.index === fold);
    expect(items[at]).toMatchObject({ open: true, count: row.lines.length });
    expect(items[at + 1]).toMatchObject({ type: 'line', line: row.lines[0] });
  });

  it('describes the guard script and Disconnect plainly', () => {
    const [guard, settings] = connectReview().files;
    if (!guard || !settings) throw new Error('the fixture has two files');
    expect(noteText('connect', guard, [], true)).toMatch(/exits quietly/u);
    expect(noteText('disconnect', settings, [], true)).toBe(
      'Hooks: Nakama’s entries come out. Your own hooks stay as they are.',
    );
  });
});
