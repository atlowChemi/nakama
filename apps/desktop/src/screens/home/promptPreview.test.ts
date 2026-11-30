import { describe, expect, it } from 'vitest';

import { stripInjectedBlocks } from './promptPreview';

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
        ' <system-reminder>a</system-reminder>\n\n<local_command-2>b</local_command-2><x>c</x> Fix login bug',
      ),
    ).toBe('Fix login bug');
  });

  it('leaves nothing of a preview made only of blocks', () => {
    expect(stripInjectedBlocks('<system-reminder>a</system-reminder>\n<note>b</note>\n')).toBe('');
  });

  it('keeps an unclosed tag as it is', () => {
    expect(stripInjectedBlocks('<system-reminder> Linked sessions now (status, not an…')).toBe(
      '<system-reminder> Linked sessions now (status, not an…',
    );
    // A block closed by another tag's name is not closed.
    expect(stripInjectedBlocks('<a>x</b> Fix login bug')).toBe('<a>x</b> Fix login bug');
  });

  it("keeps a tag in the middle of the user's text, and tags outside the pattern", () => {
    expect(stripInjectedBlocks('Fix <b>login</b> bug')).toBe('Fix <b>login</b> bug');
    expect(stripInjectedBlocks('<note>a</note> Fix <b>login</b> bug')).toBe('Fix <b>login</b> bug');
    expect(stripInjectedBlocks('<Div>a</Div> Fix login bug')).toBe('<Div>a</Div> Fix login bug');
  });
});
