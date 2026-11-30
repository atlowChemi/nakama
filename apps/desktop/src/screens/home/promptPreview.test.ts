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

  it('reads a leading block cut off before its closing tag as no preview', () => {
    // Previews stored before the helper stripped blocks were cut at 500 characters.
    expect(stripInjectedBlocks('<system-reminder>\nLinked sessions now (status, not an…')).toBe('');
    expect(stripInjectedBlocks('<system-reminder> Fix login bug')).toBe('');
    // After complete blocks too.
    expect(stripInjectedBlocks('<note>a</note>\n<system-reminder>The user forked this…')).toBe('');
    // A closing tag of another name does not close the block.
    expect(stripInjectedBlocks('<a>x</b> Fix login bug')).toBe('');
  });

  it('drops a leading block its matching closing tag closes', () => {
    expect(
      stripInjectedBlocks('<system-reminder>a <b>b</b> c</system-reminder> Fix login bug'),
    ).toBe('Fix login bug');
  });

  it('leaves a prompt that only contains < later on unchanged', () => {
    expect(stripInjectedBlocks('Fix login bug when a < b')).toBe('Fix login bug when a < b');
    expect(stripInjectedBlocks('Fix the <system-reminder> parser')).toBe(
      'Fix the <system-reminder> parser',
    );
    expect(stripInjectedBlocks('< not a tag> Fix login bug')).toBe('< not a tag> Fix login bug');
  });

  it("keeps a tag in the middle of the user's text, and tags outside the pattern", () => {
    expect(stripInjectedBlocks('Fix <b>login</b> bug')).toBe('Fix <b>login</b> bug');
    expect(stripInjectedBlocks('<note>a</note> Fix <b>login</b> bug')).toBe('Fix <b>login</b> bug');
    expect(stripInjectedBlocks('<Div>a</Div> Fix login bug')).toBe('<Div>a</Div> Fix login bug');
  });
});
