import { describe, expect, it } from 'vitest';

import { AGENT_REPLY, HOSTILE_HTML, HOSTILE_LINKS, REMOTE_IMAGE } from './fixtures';
import type { MdBlock, MdInline } from './nodes';
import { parseMarkdown, withoutTrailingMarkers } from './parse';

/** Every inline node in `blocks`, depth first. */
function allInlines(blocks: readonly MdBlock[]): MdInline[] {
  const out: MdInline[] = [];
  const visitInline = (nodes: readonly MdInline[]) => {
    for (const node of nodes) {
      out.push(node);
      if ('children' in node) visitInline(node.children);
    }
  };
  const visit = (nodes: readonly MdBlock[]) => {
    for (const node of nodes) {
      switch (node.type) {
        case 'paragraph':
        case 'heading':
          visitInline(node.children);
          break;
        case 'list':
          for (const item of node.items) visit(item.children);
          break;
        case 'quote':
          visit(node.children);
          break;
        case 'table':
          for (const cell of [...node.head, ...node.rows.flat()]) visitInline(cell);
          break;
        case 'code':
        case 'rule':
        case 'text':
          break;
      }
    }
  };
  visit(blocks);
  return out;
}

/** The inline text a reader sees in `blocks`. */
function textOf(blocks: readonly MdBlock[]): string {
  return allInlines(blocks)
    .map((node) => (node.type === 'text' || node.type === 'code' ? node.text : ''))
    .join('');
}

describe('parseMarkdown', () => {
  it('reads what agents write into our own blocks', () => {
    const blocks = parseMarkdown(AGENT_REPLY);
    expect(blocks.map((block) => block.type)).toEqual([
      'heading',
      'paragraph',
      'list',
      'list',
      'code',
      'table',
      'quote',
      'paragraph',
    ]);
    const [, , steps, tasks, code, table] = blocks;
    expect(steps).toMatchObject({ type: 'list', ordered: true, start: 1 });
    expect(tasks).toMatchObject({
      type: 'list',
      ordered: false,
      items: [{ task: 'done' }, { task: 'open' }],
    });
    expect(code).toMatchObject({ type: 'code', lang: 'rust', complete: true });
    expect(table).toMatchObject({ type: 'table', align: ['left', 'right'] });
  });

  it('links bare URLs and e-mail addresses', () => {
    const links = allInlines(parseMarkdown(AGENT_REPLY)).filter((node) => node.type === 'link');
    expect(links.map((link) => link.type === 'link' && link.href)).toEqual([
      'https://example.com/docs',
      'https://example.com/spec',
      'mailto:ops@example.com',
    ]);
  });

  it('keeps raw HTML and script as text', () => {
    const blocks = parseMarkdown(HOSTILE_HTML);
    const text = JSON.stringify(blocks);
    expect(text).toContain('<script>alert(1)</script>');
    expect(text).toContain('<img src=x onerror=\\"alert(1)\\">');
    // Only the bare https URL inside the iframe's text is linked, as any bare URL is.
    const links = allInlines(blocks).filter((node) => node.type === 'link');
    expect(links.map((link) => link.type === 'link' && link.href)).toEqual([
      'https://example.com/',
    ]);
  });

  it('makes no link of a dangerous, encoded, relative or protocol-relative URL', () => {
    const links = allInlines(parseMarkdown(HOSTILE_LINKS)).filter((node) => node.type === 'link');
    const hrefs = links.map((link) => (link.type === 'link' ? link.href : 'image'));
    // Only the safe link keeps an href; the rest are text, or links without one.
    expect(hrefs.filter((href) => href !== null)).toEqual(['https://example.com/ok']);
  });

  it('never loads an image: it becomes a link with its alt text, or text', () => {
    const images = allInlines(parseMarkdown(REMOTE_IMAGE)).filter((node) => node.type === 'image');
    expect(images).toEqual([
      { type: 'image', href: 'https://example.com/pixel.png', alt: 'tracking pixel' },
      { type: 'image', href: null, alt: 'data image' },
    ]);
  });

  it('keeps the text of everything it reads', () => {
    expect(textOf(parseMarkdown('A *b* `c` ~~d~~ **e**'))).toBe('A b c d e');
  });

  it('gives blocks keys that stay while a message grows', () => {
    const before = parseMarkdown('# Title\n\nFirst paragraph.\n\nSecond', { streaming: true });
    const after = parseMarkdown('# Title\n\nFirst paragraph.\n\nSecond paragraph, longer.', {
      streaming: true,
    });
    expect(after.map((block) => block.key)).toEqual(before.map((block) => block.key));
  });
});

describe('streaming', () => {
  it('leaves out a last line of block markers only', () => {
    expect(withoutTrailingMarkers('Some text\n-')).toBe('Some text');
    expect(withoutTrailingMarkers('Some text\n#')).toBe('Some text');
    expect(withoutTrailingMarkers('Some text\n> ')).toBe('Some text');
    expect(withoutTrailingMarkers('Some text\n2.')).toBe('Some text');
    expect(withoutTrailingMarkers('Some text\n===')).toBe('Some text');
    expect(withoutTrailingMarkers('Some text\n- item')).toBe('Some text\n- item');
    expect(withoutTrailingMarkers('-')).toBe('');
  });

  it('never turns the line above into a heading while a list starts', () => {
    const blocks = parseMarkdown('Some text\n-', { streaming: true });
    expect(blocks.map((block) => block.type)).toEqual(['paragraph']);
  });

  it('marks an unclosed fence incomplete, and a closed one complete', () => {
    const open = parseMarkdown('```ts\nconst a = 1;', { streaming: true });
    expect(open[0]).toMatchObject({ type: 'code', complete: false });
    const closed = parseMarkdown('```ts\nconst a = 1;\n```\nmore', { streaming: true });
    expect(closed[0]).toMatchObject({ type: 'code', complete: true });
    const done = parseMarkdown('```ts\nconst a = 1;');
    expect(done[0]).toMatchObject({ type: 'code', complete: true });
  });

  it('sees a fence closed inside a quote, nested or not', () => {
    const quoted = parseMarkdown('> ```ts\n> let a = 1;\n> ```', { streaming: true });
    expect(quoted[0]?.type === 'quote' && quoted[0].children[0]).toMatchObject({
      type: 'code',
      complete: true,
    });
    const nested = parseMarkdown('> > ```\n> > x\n> > ```', { streaming: true });
    const inner = nested[0]?.type === 'quote' ? nested[0].children[0] : null;
    expect(inner?.type === 'quote' && inner.children[0]).toMatchObject({
      type: 'code',
      complete: true,
    });
  });

  it('takes off only the quote markers of the quotes the fence is in', () => {
    // Not in a quote: `> ```` is a line of the fence's text.
    const text = parseMarkdown('```md\n> ```', { streaming: true });
    expect(text[0]).toMatchObject({ type: 'code', complete: false });
    // In one quote: a second marker is the fence's text too.
    const deeper = parseMarkdown('> ```md\n> > ```', { streaming: true });
    expect(deeper[0]?.type === 'quote' && deeper[0].children[0]).toMatchObject({
      type: 'code',
      complete: false,
    });
  });

  it('does not take a line with an info string, or a shorter run, for a closing fence', () => {
    const info = parseMarkdown('```md\nHere is one:\n```ts', { streaming: true });
    expect(info[0]).toMatchObject({ type: 'code', complete: false });
    const shorter = parseMarkdown('````\nx\n```', { streaming: true });
    expect(shorter[0]).toMatchObject({ type: 'code', complete: false });
  });
});
