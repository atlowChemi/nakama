import { defineComponent, h, type PropType, type VNode } from 'vue';

import type { HighlightedLine } from './highlight';

/**
 * The children of a code element: highlighted tokens coloured through CSSOM, or the plain code.
 * Only lines `from` to `to` (exclusive) get their token spans; the others are plain text of the
 * same length, so a long block scrolled inside its box renders spans only near what shows.
 */
function tokenChildren(
  code: string,
  lines: readonly HighlightedLine[] | null,
  from: number,
  to: number,
): (VNode | string)[] {
  if (!lines) return [code];
  const children: (VNode | string)[] = [];
  lines.forEach((line, row) => {
    if (row > 0) children.push('\n');
    if (row < from || row >= to) {
      children.push(line.map((token) => token.text).join(''));
      return;
    }
    line.forEach((token, column) => {
      children.push(
        h(
          'span',
          {
            key: `${row}:${column}`,
            style: {
              color: token.color ?? undefined,
              fontStyle: token.italic ? 'italic' : undefined,
              fontWeight: token.bold ? 'bold' : undefined,
            },
          },
          token.text,
        ),
      );
    });
  });
  return children;
}

const PROPS = {
  code: { type: String, required: true },
  lines: { type: Array as PropType<readonly HighlightedLine[] | null>, default: null },
  from: { type: Number, default: 0 },
  to: { type: Number, default: Number.POSITIVE_INFINITY },
} as const;

/** A code block's lines in a `<code>` element. */
export const CodeLines = defineComponent({
  name: 'CodeLines',
  props: PROPS,
  setup(props) {
    return () => h('code', tokenChildren(props.code, props.lines, props.from, props.to));
  },
});

/**
 * The same lines without an element of their own, for a `<code>` or a line that has its own
 * attributes (a tooltip's trigger, a cut-off line). The text is the same, highlighted or not.
 */
export const CodeTokens = defineComponent({
  name: 'CodeTokens',
  props: PROPS,
  setup(props) {
    return () => tokenChildren(props.code, props.lines, props.from, props.to);
  },
});
