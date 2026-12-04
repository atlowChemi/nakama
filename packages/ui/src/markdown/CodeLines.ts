import { defineComponent, h, type PropType, type VNode } from 'vue';

import type { HighlightedLine } from './highlight';

/**
 * A code block's lines: highlighted tokens coloured through CSSOM, or the plain code. Only lines
 * `from` to `to` (exclusive) get their token spans; the others are plain text of the same length,
 * so a long block scrolled inside its box renders spans only near what shows.
 */
export const CodeLines = defineComponent({
  name: 'CodeLines',
  props: {
    code: { type: String, required: true },
    lines: { type: Array as PropType<readonly HighlightedLine[] | null>, default: null },
    from: { type: Number, default: 0 },
    to: { type: Number, default: Number.POSITIVE_INFINITY },
  },
  setup(props) {
    return () => {
      const { lines } = props;
      if (!lines) return h('code', props.code);
      const children: (VNode | string)[] = [];
      lines.forEach((line, row) => {
        if (row > 0) children.push('\n');
        if (row < props.from || row >= props.to) {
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
      return h('code', children);
    };
  },
});
