/**
 * Drawing the markdown tree (ADR 0003): each node becomes an element through Vue's `h`, so every
 * text is a text node and every attribute is set by Vue. No HTML string is built, and no markup is
 * ever inserted from a string (`raw-markup.test.ts` checks this folder).
 */
import { defineComponent, h, type PropType, type VNode, type VNodeChild } from 'vue';

import MdCodeBlock from './MdCodeBlock.vue';
import type { MdAlign, MdBlock, MdInline } from './nodes';

/** Called with a link's URL when it is clicked: the app opens it in the browser. */
export type OpenLink = (href: string) => void;

/**
 * A link that opens `href` outside the app, by a click or a middle click: the webview never
 * navigates or opens a window. Its title shows where it goes, since the text may say otherwise.
 */
function link(href: string, children: string | VNodeChild[], openLink: OpenLink): VNode {
  const open = (event: MouseEvent) => {
    event.preventDefault();
    openLink(href);
  };
  return h(
    'a',
    {
      class: 'md-link',
      href,
      title: href,
      rel: 'noreferrer noopener',
      onClick: open,
      // The middle button: a new window in a browser, the same outside app here.
      onAuxclick: (event: MouseEvent) => {
        if (event.button === 1) open(event);
      },
    },
    children,
  );
}

function inline(node: MdInline, index: number, openLink: OpenLink): VNodeChild {
  switch (node.type) {
    case 'text':
      return node.text;
    case 'code':
      return h('code', { key: index, class: 'md-code-inline mono' }, node.text);
    case 'strong':
      return h('strong', { key: index }, inlines(node.children, openLink));
    case 'em':
      return h('em', { key: index }, inlines(node.children, openLink));
    case 'strike':
      return h('s', { key: index }, inlines(node.children, openLink));
    case 'link':
      return node.href
        ? link(node.href, inlines(node.children, openLink), openLink)
        : h('span', { key: index }, inlines(node.children, openLink));
    case 'image': {
      // Never loaded: a link to it, named by its alt text.
      const label = `Image: ${node.alt || 'no description'}`;
      return node.href ? link(node.href, label, openLink) : label;
    }
    case 'break':
      return h('br', { key: index });
  }
}

function inlines(nodes: readonly MdInline[], openLink: OpenLink): VNodeChild[] {
  return nodes.map((node, index) => inline(node, index, openLink));
}

function alignClass(align: MdAlign | undefined): string | undefined {
  return align ? `md-align-${align}` : undefined;
}

function block(node: MdBlock, openLink: OpenLink): VNode {
  switch (node.type) {
    case 'paragraph':
      return node.tight
        ? h('span', { key: node.key, class: 'md-tight' }, inlines(node.children, openLink))
        : h('p', { key: node.key }, inlines(node.children, openLink));
    case 'heading':
      return h(`h${node.level}`, { key: node.key }, inlines(node.children, openLink));
    case 'code':
      return h(MdCodeBlock, {
        key: node.key,
        code: node.code,
        lang: node.lang,
        complete: node.complete,
      });
    case 'list':
      return h(
        node.ordered ? 'ol' : 'ul',
        {
          key: node.key,
          start: node.ordered && node.start !== 1 ? node.start : undefined,
          class: { 'md-tasks': node.items.some((item) => item.task !== null) },
        },
        node.items.map((item) =>
          h('li', { key: item.key, class: { 'md-task': item.task !== null } }, [
            item.task === null
              ? null
              : h('span', { class: ['md-task-box', `md-task-box--${item.task}`] }, [
                  h(
                    'span',
                    { class: 'visually-hidden' },
                    item.task === 'done' ? 'Done: ' : 'To do: ',
                  ),
                ]),
            ...blocks(item.children, openLink),
          ]),
        ),
      );
    case 'quote':
      return h('blockquote', { key: node.key }, blocks(node.children, openLink));
    case 'table':
      return h('div', { key: node.key, class: 'md-table', tabindex: 0 }, [
        h('table', [
          h(
            'thead',
            h(
              'tr',
              node.head.map((cell, column) =>
                h('th', { class: alignClass(node.align[column]) }, inlines(cell, openLink)),
              ),
            ),
          ),
          h(
            'tbody',
            node.rows.map((row, index) =>
              h(
                'tr',
                { key: index },
                row.map((cell, column) =>
                  h('td', { class: alignClass(node.align[column]) }, inlines(cell, openLink)),
                ),
              ),
            ),
          ),
        ]),
      ]);
    case 'rule':
      return h('hr', { key: node.key });
    case 'text':
      break;
  }
  // Text that is no markdown block, raw HTML included: shown as it was written.
  return h('p', { key: node.key, class: 'md-raw' }, node.text);
}

function blocks(nodes: readonly MdBlock[], openLink: OpenLink): VNode[] {
  return nodes.map((node) => block(node, openLink));
}

/** Draws markdown blocks; a clicked link emits `open-link` instead of navigating. */
export const MdBlocks = defineComponent({
  name: 'MdBlocks',
  props: {
    blocks: { type: Array as PropType<readonly MdBlock[]>, required: true },
  },
  emits: { 'open-link': (href: string) => typeof href === 'string' },
  setup(props, { emit }) {
    const openLink: OpenLink = (href) => {
      emit('open-link', href);
    };
    return () => blocks(props.blocks, openLink);
  },
});
