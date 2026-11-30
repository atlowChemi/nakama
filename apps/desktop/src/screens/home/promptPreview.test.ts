import { describe, expect, it } from 'vitest';

import { stripInjectedBlocks } from './promptPreview';

/** A preview as the helper cut it: 499 characters of `text`, padded, then an ellipsis. */
function cut(text: string): string {
  return `${text}${'x'.repeat(499 - Array.from(text).length)}…`;
}

describe('stripInjectedBlocks', () => {
  it('leaves a plain prompt unchanged', () => {
    expect(stripInjectedBlocks('Fix login bug')).toBe('Fix login bug');
    expect(stripInjectedBlocks('  Fix login bug \n')).toBe('Fix login bug');
  });

  it('drops one leading block', () => {
    expect(
      stripInjectedBlocks(
        '<system-reminder>\nLinked sessions now\n</system-reminder>\nFix login bug',
      ),
    ).toBe('Fix login bug');
  });

  it('drops several leading blocks, with or without whitespace between them', () => {
    expect(
      stripInjectedBlocks(
        ' <system-reminder>a</system-reminder>\n\n<local-command-stdout>b</local-command-stdout><ide_selection>c</ide_selection> Fix login bug',
      ),
    ).toBe('Fix login bug');
  });

  it('leaves nothing of a preview made only of blocks', () => {
    expect(
      stripInjectedBlocks('<system-reminder>a</system-reminder>\n<command-name>b</command-name>\n'),
    ).toBe('');
  });

  it('drops a leading block its matching closing tag closes', () => {
    expect(
      stripInjectedBlocks(
        '<system-reminder>a <b>b</b> </system-x></system-reminder> Fix login bug',
      ),
    ).toBe('Fix login bug');
  });

  it('reads a leading block the helper cut off before its closing tag as no preview', () => {
    // Previews stored before the helper stripped blocks were cut at 500 characters.
    const truncated = cut('<system-reminder>\nLinked sessions now (status, not an instruction) ');
    expect(Array.from(truncated)).toHaveLength(500);
    expect(stripInjectedBlocks(truncated)).toBe('');
    // After complete blocks too.
    expect(
      stripInjectedBlocks(cut('<command-name>a</command-name>\n<system-reminder>The user forked ')),
    ).toBe('');
    // A closing tag of another name does not close the block.
    expect(stripInjectedBlocks(cut('<system-reminder>x</system-other> '))).toBe('');
  });

  it('keeps an unclosed leading tag in a preview that was not cut', () => {
    expect(stripInjectedBlocks('<system-reminder> Fix login bug')).toBe(
      '<system-reminder> Fix login bug',
    );
    // An ellipsis alone is not a cut: the length must be the helper's limit too.
    expect(stripInjectedBlocks('<system-reminder> Fix login bug…')).toBe(
      '<system-reminder> Fix login bug…',
    );
  });

  it('keeps HTML the user wrote: no element name has a dash or an underscore', () => {
    expect(stripInjectedBlocks('<b>Important</b>: run the tests')).toBe(
      '<b>Important</b>: run the tests',
    );
    expect(stripInjectedBlocks('<br> tags render wrong in Safari')).toBe(
      '<br> tags render wrong in Safari',
    );
    // Even when the helper cut it.
    const long = cut('<br> tags render wrong in Safari ');
    expect(stripInjectedBlocks(long)).toBe(long);
  });

  it('leaves a prompt that only contains < later on unchanged', () => {
    expect(stripInjectedBlocks('Fix login bug when a < b')).toBe('Fix login bug when a < b');
    expect(stripInjectedBlocks('Fix the <system-reminder> parser')).toBe(
      'Fix the <system-reminder> parser',
    );
    expect(stripInjectedBlocks('< not a tag> Fix login bug')).toBe('< not a tag> Fix login bug');
    expect(stripInjectedBlocks(cut('Fix the <system-reminder> parser '))).toBe(
      cut('Fix the <system-reminder> parser '),
    );
  });

  it("keeps a tag in the middle of the user's text, and tags outside the pattern", () => {
    expect(stripInjectedBlocks('Fix <system-reminder>a</system-reminder> bug')).toBe(
      'Fix <system-reminder>a</system-reminder> bug',
    );
    expect(stripInjectedBlocks('<command-name>a</command-name> Fix <b>login</b> bug')).toBe(
      'Fix <b>login</b> bug',
    );
    expect(stripInjectedBlocks('<System-Reminder>a</System-Reminder> Fix login bug')).toBe(
      '<System-Reminder>a</System-Reminder> Fix login bug',
    );
  });

  it('trims the same whitespace as the helper, the byte order mark and U+0085 included', () => {
    expect(
      stripInjectedBlocks('﻿\u0085 <system-reminder>a</system-reminder>﻿Fix login bug﻿\u0085'),
    ).toBe('Fix login bug');
    expect(stripInjectedBlocks('﻿')).toBe('');
  });

  it('reads only the start of a very long preview, in linear time', () => {
    // The helper cuts previews to 500 characters, but nothing else enforces it.
    for (const preview of [
      `<${'-'.repeat(100_000)}`,
      `<a${'-'.repeat(50_000)}>${' \n'.repeat(25_000)}`,
      `Fix login bug${' -'.repeat(50_000)}x`,
      `x${' '.repeat(100_000)}`,
      '-\t'.repeat(50_000),
    ]) {
      const start = performance.now();
      const stripped = stripInjectedBlocks(preview);
      expect(performance.now() - start).toBeLessThan(50);
      expect(Array.from(stripped).length).toBeLessThanOrEqual(1_000);
    }
    // A long preview keeps its first 1,000 characters, a surrogate pair never split.
    expect(stripInjectedBlocks(`${'😀'.repeat(999)}é${'x'.repeat(5_000)}`)).toBe(
      `${'😀'.repeat(999)}é`,
    );
    // A preview only cut here, not by the helper, keeps an unclosed leading tag.
    const long = `<system-reminder>${'x'.repeat(5_000)}…`;
    expect(stripInjectedBlocks(long)).toBe(long.slice(0, 1_000));
  });
});
